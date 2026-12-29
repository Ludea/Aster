use aster_config::OidcSettings;
use aster_storage::{DomainVerifier, StorageError};
use axum::{
    Json,
    extract::{Query, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{AUTHORIZATION, COOKIE, ORIGIN, SET_COOKIE},
    },
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::CookieJar;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::OnceLock,
    time::{Duration as StdDuration, Instant},
};
use tokio::sync::RwLock;
use url::Url;
use uuid::Uuid;

fn origin_from_url(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    let host = url.host()?;
    let port = url
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Some(format!("{}://{}{}", url.scheme(), host, port))
}

fn origin_is_allowed(origin: &str, allowed_origins: &[String], api_origin: Option<&str>) -> bool {
    api_origin == Some(origin)
        || allowed_origins
            .iter()
            .any(|configured| configured.trim_end_matches('/') == origin)
}

/// Reject cross-origin state-changing requests carrying a browser session
/// unless their Origin is explicitly configured. This complements SameSite=None
/// cookies for dashboards hosted on a separate allowed origin.
pub(crate) async fn enforce_session_origin(
    State(state): State<crate::ingestion::AppState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let unsafe_method = request.method() != axum::http::Method::GET
        && request.method() != axum::http::Method::HEAD
        && request.method() != axum::http::Method::OPTIONS;
    if !unsafe_method {
        return next.run(request).await;
    }

    let has_session_cookie = request
        .headers()
        .get(COOKIE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|cookies| {
            cookies.split(';').any(|cookie| {
                cookie
                    .trim()
                    .split_once('=')
                    .is_some_and(|(name, value)| name == "aster_session" && !value.is_empty())
            })
        });
    if !has_session_cookie {
        return next.run(request).await;
    }

    let api_origin = state
        .oidc
        .as_ref()
        .and_then(|settings| origin_from_url(&settings.redirect_uri));
    let origin = request
        .headers()
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok());
    // Cookie-authenticated state changes must carry an explicit, allowlisted
    // Origin. Treat a missing or malformed Origin as a failed CSRF check.
    if !origin.is_some_and(|origin| {
        origin_is_allowed(origin, &state.allowed_origins, api_origin.as_deref())
    }) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

/// Preserve the original request target for handlers whose legacy API-key
/// contract selects a project from query parameters. This header is always
/// overwritten at the trusted server boundary.
pub(crate) async fn attach_request_uri(
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Some(path_and_query) = request.uri().path_and_query()
        && let Ok(value) = HeaderValue::from_str(&path_and_query.to_string())
    {
        request.headers_mut().insert("x-aster-request-uri", value);
    }
    next.run(request).await
}

pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;

    (scheme.eq_ignore_ascii_case("Bearer") && !token.is_empty() && !token.contains(' '))
        .then_some(token)
}

/// Secrets that must be stored server-side and bound to the browser session before redirecting.
#[allow(dead_code)] // Consumed by the login route when the callback flow is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OidcAuthorizationRequest {
    pub authorization_url: Url,
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
}

/// Construct the OIDC Discovery URL from the configured issuer.
pub(crate) fn oidc_discovery_url(settings: &OidcSettings) -> Result<Url, &'static str> {
    let mut issuer =
        Url::parse(&settings.issuer).map_err(|_| "configured OIDC issuer is invalid")?;
    if issuer.scheme() != "https"
        || issuer.host_str().is_none()
        || !issuer.username().is_empty()
        || issuer.password().is_some()
        || issuer.query().is_some()
        || issuer.fragment().is_some()
    {
        return Err("configured OIDC issuer is not a safe HTTPS URL");
    }

    let path = format!(
        "{}/.well-known/openid-configuration",
        issuer.path().trim_end_matches('/')
    );
    issuer.set_path(&path);
    Ok(issuer)
}

/// The subset of OpenID Provider Metadata required by Aster's login flow.
#[derive(Debug, Clone, serde::Deserialize, PartialEq, Eq)]
pub(crate) struct OidcProviderMetadata {
    pub issuer: String,
    pub authorization_endpoint: Url,
    pub token_endpoint: Url,
    pub jwks_uri: Url,
    pub response_types_supported: Vec<String>,
    pub id_token_signing_alg_values_supported: Vec<String>,
    pub code_challenge_methods_supported: Vec<String>,
    pub token_endpoint_auth_methods_supported: Option<Vec<String>>,
}

/// Validate discovery metadata before any endpoint is used. OIDC requires an
/// exact issuer match; accepting HTTP, URL credentials, or fragments here
/// would allow metadata to redirect credentials or tokens to an unsafe host.
pub(crate) fn validate_oidc_provider_metadata(
    settings: &OidcSettings,
    metadata: &OidcProviderMetadata,
) -> Result<(), &'static str> {
    let expected_issuer =
        Url::parse(&settings.issuer).map_err(|_| "configured OIDC issuer is invalid")?;
    if expected_issuer.scheme() != "https"
        || expected_issuer.host_str().is_none()
        || !expected_issuer.username().is_empty()
        || expected_issuer.password().is_some()
        || expected_issuer.query().is_some()
        || expected_issuer.fragment().is_some()
    {
        return Err("configured OIDC issuer is not a safe HTTPS URL");
    }

    // OIDC Discovery requires an exact issuer string match, not URL
    // equivalence after normalization.
    if metadata.issuer != settings.issuer {
        return Err("discovered OIDC issuer does not match configured issuer");
    }

    if !metadata
        .response_types_supported
        .iter()
        .any(|value| value == "code")
        || !metadata
            .id_token_signing_alg_values_supported
            .iter()
            .any(|value| value == "ES256")
        || !metadata
            .code_challenge_methods_supported
            .iter()
            .any(|value| value == "S256")
        || metadata
            .token_endpoint_auth_methods_supported
            .as_ref()
            .is_some_and(|methods| !methods.iter().any(|method| method == "client_secret_basic"))
    {
        return Err(
            "OIDC provider does not advertise the required Kanidm-compatible security features",
        );
    }

    for endpoint in [
        &metadata.authorization_endpoint,
        &metadata.token_endpoint,
        &metadata.jwks_uri,
    ] {
        if endpoint.scheme() != "https"
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.fragment().is_some()
        {
            return Err("OIDC metadata contains an unsafe endpoint");
        }
    }

    Ok(())
}

/// Retrieve and validate provider metadata before constructing an authorization URL.
pub(crate) async fn discover_oidc_provider(
    settings: &OidcSettings,
    http: &DomainVerifier,
) -> Result<OidcProviderMetadata, StorageError> {
    let discovery_url = oidc_discovery_url(settings).map_err(StorageError::OrganizationAccess)?;
    let metadata = http.fetch_oidc_json(&discovery_url).await?;
    validate_oidc_provider_metadata(settings, &metadata)
        .map_err(StorageError::OrganizationAccess)?;
    Ok(metadata)
}

/// Build an OIDC Authorization Code + PKCE request.
///
/// The caller must persist state, nonce and code_verifier in a short-lived,
/// single-use server-side transaction before returning the authorization URL.
/// Never put the verifier or nonce in a browser-visible query parameter.
#[allow(dead_code)] // Kept ready for the login route; no incomplete route is exposed.
pub(crate) fn build_oidc_authorization_request(
    settings: &OidcSettings,
    authorization_endpoint: &Url,
) -> Result<OidcAuthorizationRequest, &'static str> {
    if authorization_endpoint.scheme() != "https"
        || authorization_endpoint.host_str().is_none()
        || !authorization_endpoint.username().is_empty()
        || authorization_endpoint.password().is_some()
        || authorization_endpoint.fragment().is_some()
    {
        return Err("OIDC authorization endpoint must be a safe HTTPS URL");
    }

    let mut authorization_url = authorization_endpoint.clone();
    let state = random_token();
    let nonce = random_token();
    let code_verifier = random_token();
    let code_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()));

    authorization_url
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &settings.client_id)
        .append_pair("redirect_uri", &settings.redirect_uri)
        .append_pair("scope", "openid email profile")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256");

    Ok(OidcAuthorizationRequest {
        authorization_url,
        state,
        nonce,
        code_verifier,
    })
}

#[allow(dead_code)] // Consumed by the callback once the route is enabled.
#[derive(Deserialize)]
pub(crate) struct OidcTokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: Option<u64>,
    pub id_token: String,
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
}

#[derive(Deserialize)]
struct OidcJwks {
    keys: Vec<OidcJwk>,
}

#[derive(Deserialize)]
struct OidcJwk {
    kty: String,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    key_use: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OidcAudience {
    One(String),
    Many(Vec<String>),
}

impl OidcAudience {
    fn contains(&self, client_id: &str) -> bool {
        match self {
            Self::One(value) => value == client_id,
            Self::Many(values) => values.iter().any(|value| value == client_id),
        }
    }

    fn is_multiple(&self) -> bool {
        matches!(self, Self::Many(values) if values.len() > 1)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct OidcIdTokenClaims {
    pub iss: String,
    pub sub: String,
    aud: OidcAudience,
    pub exp: i64,
    pub iat: i64,
    pub nbf: Option<i64>,
    pub nonce: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
    azp: Option<String>,
}

/// Exchange the authorization code at the discovered token endpoint.
/// Kanidm confidential clients authenticate with HTTP Basic; PKCE remains mandatory.
#[allow(dead_code)] // Consumed by the callback once the route is enabled.
pub(crate) async fn exchange_oidc_code(
    settings: &OidcSettings,
    metadata: &OidcProviderMetadata,
    http: &DomainVerifier,
    code: &str,
    code_verifier: &str,
) -> Result<OidcTokenResponse, StorageError> {
    let form = {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", &settings.redirect_uri)
            .append_pair("code_verifier", code_verifier);
        serializer.finish()
    };
    http.post_oidc_form(
        &metadata.token_endpoint,
        &settings.client_id,
        &settings.client_secret,
        &form,
    )
    .await
}

const OIDC_JWKS_CACHE_TTL: StdDuration = StdDuration::from_secs(300);
static OIDC_JWKS_CACHE: OnceLock<RwLock<HashMap<String, (Instant, serde_json::Value)>>> =
    OnceLock::new();

/// Fetch signing keys with a short-lived cache. A missing key identifier triggers
/// one forced refresh in the callback, allowing provider key rotation without
/// trusting a stale JWKS indefinitely.
async fn load_oidc_jwks(
    metadata: &OidcProviderMetadata,
    http: &DomainVerifier,
    force_refresh: bool,
) -> Result<serde_json::Value, StorageError> {
    let cache = OIDC_JWKS_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let cache_key = metadata.jwks_uri.as_str().to_owned();
    let mut entries = cache.write().await;
    if !force_refresh
        && let Some((expires_at, document)) = entries.get(&cache_key)
        && *expires_at > Instant::now()
    {
        return Ok(document.clone());
    }

    let document: serde_json::Value = http.fetch_oidc_json(&metadata.jwks_uri).await?;
    entries.insert(
        cache_key,
        (Instant::now() + OIDC_JWKS_CACHE_TTL, document.clone()),
    );
    Ok(document)
}

pub(crate) async fn fetch_oidc_jwks(
    metadata: &OidcProviderMetadata,
    http: &DomainVerifier,
) -> Result<serde_json::Value, StorageError> {
    load_oidc_jwks(metadata, http, false).await
}

pub(crate) async fn refresh_oidc_jwks(
    metadata: &OidcProviderMetadata,
    http: &DomainVerifier,
) -> Result<serde_json::Value, StorageError> {
    load_oidc_jwks(metadata, http, true).await
}

/// Verify an ES256 ID token and its security-critical OIDC claims.
/// Only P-256 signing keys are accepted; no algorithm or key-type fallback is attempted.
#[allow(dead_code)] // Consumed by the callback once the route is enabled.
pub(crate) fn verify_oidc_id_token(
    id_token: &str,
    settings: &OidcSettings,
    expected_nonce: &str,
    jwks_document: &serde_json::Value,
    now_unix: i64,
) -> Result<OidcIdTokenClaims, &'static str> {
    let mut segments = id_token.split('.');
    let encoded_header = segments.next().ok_or("malformed ID token")?;
    let encoded_claims = segments.next().ok_or("malformed ID token")?;
    let encoded_signature = segments.next().ok_or("malformed ID token")?;
    if segments.next().is_some() {
        return Err("malformed ID token");
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(encoded_header)
        .map_err(|_| "malformed ID token header")?;
    let header: serde_json::Value =
        serde_json::from_slice(&header_bytes).map_err(|_| "malformed ID token header")?;
    if header.get("alg").and_then(|value| value.as_str()) != Some("ES256") {
        return Err("ID token must use ES256");
    }
    if header.get("crit").is_some()
        || header.get("b64").and_then(serde_json::Value::as_bool) == Some(false)
    {
        return Err("ID token uses unsupported JOSE header parameters");
    }
    let kid = header
        .get("kid")
        .and_then(|value| value.as_str())
        .ok_or("ID token has no key identifier")?;

    let jwks: OidcJwks =
        serde_json::from_value(jwks_document.clone()).map_err(|_| "invalid OIDC JWKS")?;
    let mut matching = jwks.keys.iter().filter(|key| {
        key.kid.as_deref() == Some(kid)
            && key.kty == "EC"
            && key.crv.as_deref() == Some("P-256")
            && key.alg.as_deref().is_none_or(|alg| alg == "ES256")
            && key.key_use.as_deref().is_none_or(|usage| usage == "sig")
    });
    let jwk = matching.next().ok_or("no matching ES256 signing key")?;
    if matching.next().is_some() {
        return Err("ambiguous OIDC signing key identifier");
    }

    let x = URL_SAFE_NO_PAD
        .decode(jwk.x.as_deref().ok_or("JWK is missing x coordinate")?)
        .map_err(|_| "invalid JWK x coordinate")?;
    let y = URL_SAFE_NO_PAD
        .decode(jwk.y.as_deref().ok_or("JWK is missing y coordinate")?)
        .map_err(|_| "invalid JWK y coordinate")?;
    if x.len() != 32 || y.len() != 32 {
        return Err("invalid P-256 JWK coordinate length");
    }
    let mut public_key = [0_u8; 65];
    public_key[0] = 0x04;
    public_key[1..33].copy_from_slice(&x);
    public_key[33..65].copy_from_slice(&y);

    let signature = URL_SAFE_NO_PAD
        .decode(encoded_signature)
        .map_err(|_| "invalid ID token signature encoding")?;
    if signature.len() != 64 {
        return Err("invalid ES256 signature length");
    }
    let signed_data = format!("{encoded_header}.{encoded_claims}");
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, public_key)
        .verify(signed_data.as_bytes(), &signature)
        .map_err(|_| "ID token signature verification failed")?;

    let claims_bytes = URL_SAFE_NO_PAD
        .decode(encoded_claims)
        .map_err(|_| "malformed ID token claims")?;
    let claims: OidcIdTokenClaims =
        serde_json::from_slice(&claims_bytes).map_err(|_| "invalid ID token claims")?;

    if claims.iss != settings.issuer {
        return Err("ID token issuer mismatch");
    }
    if !claims.aud.contains(&settings.client_id) {
        return Err("ID token audience mismatch");
    }
    if claims.aud.is_multiple() && claims.azp.as_deref() != Some(settings.client_id.as_str()) {
        return Err("ID token authorized party mismatch");
    }
    if claims
        .azp
        .as_deref()
        .is_some_and(|azp| azp != settings.client_id.as_str())
    {
        return Err("ID token authorized party mismatch");
    }
    if claims.exp <= now_unix
        || claims.iat > now_unix + 60
        || claims
            .nbf
            .is_some_and(|not_before| not_before > now_unix + 60)
    {
        return Err("ID token is expired or issued in the future");
    }
    if claims.nonce != expected_nonce {
        return Err("ID token nonce mismatch");
    }
    if claims.sub.is_empty() || claims.email.is_empty() || !claims.email_verified {
        return Err("ID token does not contain a verified user identity");
    }
    Ok(claims)
}

fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
#[derive(Deserialize)]
pub(crate) struct OidcCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct OidcLoginQuery {
    return_to: Option<String>,
}

fn safe_return_path(value: &str) -> bool {
    value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\\')
        && !value.chars().any(char::is_control)
}

fn safe_return_url(value: &str, allowed_origins: &[String], api_origin: Option<&str>) -> bool {
    if safe_return_path(value) {
        return true;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    let Some(host) = url.host() else {
        return false;
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url
            .query()
            .is_some_and(|query| query.chars().any(char::is_control))
    {
        return false;
    }
    let port = url
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    let origin = format!("{}://{}{}", url.scheme(), host, port);
    origin_is_allowed(&origin, allowed_origins, api_origin)
}

pub(crate) async fn oidc_login(
    State(state): State<crate::ingestion::AppState>,
    Query(query): Query<OidcLoginQuery>,
) -> Response {
    let (Some(settings), Some(metadata)) = (state.oidc.clone(), state.oidc_metadata.clone()) else {
        return (StatusCode::NOT_FOUND, "OIDC login is not configured").into_response();
    };
    let request =
        match build_oidc_authorization_request(&settings, &metadata.authorization_endpoint) {
            Ok(request) => request,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    let state_digest = Sha256::digest(request.state.as_bytes());
    if state
        .postgres
        .create_oidc_login_transaction(
            &state_digest,
            &request.nonce,
            &request.code_verifier,
            Utc::now() + Duration::minutes(10),
        )
        .await
        .is_err()
    {
        tracing::error!("failed to persist OIDC login transaction");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let secure = if settings.redirect_uri.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "aster_oidc_state={}; Path=/; Max-Age=600; HttpOnly; SameSite=Lax{secure}",
        request.state
    );
    let return_to = query
        .return_to
        .as_deref()
        .filter(|value| {
            let api_origin = origin_from_url(&settings.redirect_uri);
            safe_return_url(value, &state.allowed_origins, api_origin.as_deref())
        })
        .unwrap_or("/");
    let return_cookie = format!(
        "aster_return_to={}; Path=/; Max-Age=600; HttpOnly; SameSite=Lax{secure}",
        URL_SAFE_NO_PAD.encode(return_to.as_bytes())
    );
    let mut response = Redirect::temporary(request.authorization_url.as_str()).into_response();
    match (
        HeaderValue::from_str(&cookie),
        HeaderValue::from_str(&return_cookie),
    ) {
        (Ok(state_cookie), Ok(return_cookie)) => {
            response.headers_mut().append(SET_COOKIE, state_cookie);
            response.headers_mut().append(SET_COOKIE, return_cookie);
            response
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn oidc_callback(
    State(state): State<crate::ingestion::AppState>,
    Query(query): Query<OidcCallbackQuery>,
    cookies: CookieJar,
) -> Response {
    oidc_callback_inner(state, query, cookies).await
}

async fn oidc_callback_inner(
    state: crate::ingestion::AppState,
    query: OidcCallbackQuery,
    cookies: CookieJar,
) -> Response {
    let (Some(settings), Some(metadata)) = (state.oidc.clone(), state.oidc_metadata.clone()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let http = state.domain_verifier.clone();
    if query.error.is_some() {
        return (
            StatusCode::UNAUTHORIZED,
            "OIDC authentication was not completed",
        )
            .into_response();
    }
    let (Some(code), Some(state_value)) = (query.code, query.state) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if code.is_empty() || code.len() > 4096 || state_value.len() > 256 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let browser_state = state_cookie(&cookies).map(str::to_owned);
    if browser_state.as_deref() != Some(state_value.as_str()) {
        return (StatusCode::UNAUTHORIZED, "Invalid OIDC browser state").into_response();
    }

    let state_digest = Sha256::digest(state_value.as_bytes());
    let transaction = match state
        .postgres
        .consume_oidc_login_transaction(&state_digest)
        .await
    {
        Ok(Some(transaction)) => transaction,
        Ok(None) => {
            return (StatusCode::UNAUTHORIZED, "Invalid or expired OIDC state").into_response();
        }
        Err(_) => {
            tracing::error!("failed to consume OIDC login transaction");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    let tokens = match exchange_oidc_code(
        &settings,
        &metadata,
        &http,
        &code,
        &transaction.code_verifier,
    )
    .await
    {
        Ok(tokens)
            if tokens.token_type.eq_ignore_ascii_case("bearer")
                && !tokens.access_token.is_empty() =>
        {
            tokens
        }
        _ => {
            tracing::warn!("OIDC authorization-code exchange failed");
            return (StatusCode::UNAUTHORIZED, "OIDC authentication failed").into_response();
        }
    };
    let jwks = match fetch_oidc_jwks(&metadata, &http).await {
        Ok(jwks) => jwks,
        Err(_) => {
            tracing::error!("failed to retrieve OIDC signing keys");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    let now = Utc::now().timestamp();
    let claims =
        match verify_oidc_id_token(&tokens.id_token, &settings, &transaction.nonce, &jwks, now) {
            Ok(claims) => claims,
            Err("no matching ES256 signing key") => {
                let refreshed = match refresh_oidc_jwks(&metadata, &http).await {
                    Ok(jwks) => jwks,
                    Err(_) => {
                        tracing::error!("failed to refresh rotated OIDC signing keys");
                        return StatusCode::BAD_GATEWAY.into_response();
                    }
                };
                match verify_oidc_id_token(
                    &tokens.id_token,
                    &settings,
                    &transaction.nonce,
                    &refreshed,
                    now,
                ) {
                    Ok(claims) => claims,
                    Err(reason) => {
                        tracing::warn!(reason, "OIDC ID token rejected after JWKS refresh");
                        return (StatusCode::UNAUTHORIZED, "OIDC authentication failed")
                            .into_response();
                    }
                }
            }
            Err(reason) => {
                tracing::warn!(reason, "OIDC ID token rejected");
                return (StatusCode::UNAUTHORIZED, "OIDC authentication failed").into_response();
            }
        };

    let user = match state
        .postgres
        .upsert_oidc_user(
            &claims.iss,
            &claims.sub,
            &claims.email,
            claims.email_verified,
            claims.name.as_deref(),
        )
        .await
    {
        Ok(user) => user,
        Err(_) => {
            tracing::error!("failed to persist validated OIDC identity");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    let session_token = random_token();
    let session_digest = session_token_digest(&session_token, &settings.session_secret);
    if state
        .postgres
        .create_user_session(user.id, &session_digest, Utc::now() + Duration::hours(12))
        .await
        .is_err()
    {
        tracing::error!("failed to create browser session");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    let (same_site, secure) = if settings.redirect_uri.starts_with("https://") {
        ("None", "; Secure")
    } else {
        ("Lax", "")
    };
    let cookie = format!(
        "aster_session={session_token}; Path=/; Max-Age=43200; HttpOnly; SameSite={same_site}{secure}"
    );
    let return_to = cookies
        .get("aster_return_to")
        .and_then(|cookie| URL_SAFE_NO_PAD.decode(cookie.value()).ok())
        .and_then(|value| String::from_utf8(value).ok())
        .filter(|value| {
            let api_origin = origin_from_url(&settings.redirect_uri);
            safe_return_url(value, &state.allowed_origins, api_origin.as_deref())
        })
        .unwrap_or_else(|| "/".to_owned());
    let mut response = Redirect::to(&return_to).into_response();
    match HeaderValue::from_str(&cookie) {
        Ok(value) => {
            response.headers_mut().append(SET_COOKIE, value);
            let secure_suffix = if settings.redirect_uri.starts_with("https://") {
                "; Secure"
            } else {
                ""
            };
            let clear_state = format!(
                "aster_oidc_state=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure_suffix}"
            );
            let clear_return = format!(
                "aster_return_to=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure_suffix}"
            );
            if let Ok(value) = HeaderValue::from_str(&clear_state) {
                response.headers_mut().append(SET_COOKIE, value);
            }
            if let Ok(value) = HeaderValue::from_str(&clear_return) {
                response.headers_mut().append(SET_COOKIE, value);
            }
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn oidc_logout(
    State(state): State<crate::ingestion::AppState>,
    cookies: CookieJar,
) -> Response {
    if let (Some(token), Some(settings)) = (session_cookie(&cookies), state.oidc.as_ref()) {
        let digest = session_token_digest(token, &settings.session_secret);
        if state.postgres.revoke_user_session(&digest).await.is_err() {
            tracing::error!("failed to revoke browser session");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    let clear_cookie = if state
        .oidc
        .as_ref()
        .is_some_and(|settings| settings.redirect_uri.starts_with("https://"))
    {
        "aster_session=; Path=/; Max-Age=0; HttpOnly; SameSite=None; Secure"
    } else {
        "aster_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"
    };
    response
        .headers_mut()
        .insert(SET_COOKIE, HeaderValue::from_static(clear_cookie));
    response
}

fn session_token_from_headers(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get("cookie")?.to_str().ok()?;
    cookies.split(';').find_map(|cookie| {
        let (name, value) = cookie.trim().split_once('=')?;
        (name == "aster_session"
            && value.len() == 64
            && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then_some(value)
    })
}

pub(crate) async fn authenticated_user_id(
    state: &crate::ingestion::AppState,
    headers: &HeaderMap,
) -> Result<Option<Uuid>, StorageError> {
    let (Some(token), Some(settings)) = (session_token_from_headers(headers), state.oidc.as_ref())
    else {
        return Ok(None);
    };
    let digest = session_token_digest(token, &settings.session_secret);
    state.postgres.authenticate_user_session(&digest).await
}

fn session_token_digest(token: &str, secret: &str) -> [u8; 32] {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let tag = ring::hmac::sign(&key, token.as_bytes());
    let mut digest = [0_u8; 32];
    digest.copy_from_slice(tag.as_ref());
    digest
}

fn session_cookie(cookies: &CookieJar) -> Option<&str> {
    cookies
        .get("aster_session")
        .map(|cookie| cookie.value())
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn state_cookie(cookies: &CookieJar) -> Option<&str> {
    cookies
        .get("aster_oidc_state")
        .map(|cookie| cookie.value())
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[derive(serde::Serialize)]
struct SessionSummary {
    id: Uuid,
    created_at: chrono::DateTime<Utc>,
    last_seen_at: Option<chrono::DateTime<Utc>>,
    expires_at: chrono::DateTime<Utc>,
    current: bool,
}

pub(crate) async fn oidc_sessions(
    State(state): State<crate::ingestion::AppState>,
    cookies: CookieJar,
) -> Response {
    let (Some(token), Some(settings)) = (session_cookie(&cookies), state.oidc.as_ref()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let digest = session_token_digest(token, &settings.session_secret);
    let user_id = match state.postgres.authenticate_user_session(&digest).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => {
            tracing::error!("failed to authenticate session list request");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    match state.postgres.list_active_user_sessions(user_id).await {
        Ok(sessions) => Json(
            sessions
                .into_iter()
                .map(|session| SessionSummary {
                    id: session.id,
                    created_at: session.created_at,
                    last_seen_at: session.last_seen_at,
                    expires_at: session.expires_at,
                    current: session.token_digest == digest,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(_) => {
            tracing::error!("failed to list active user sessions");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub(crate) async fn revoke_oidc_session(
    State(state): State<crate::ingestion::AppState>,
    axum::extract::Path(session_id): axum::extract::Path<Uuid>,
    cookies: CookieJar,
) -> Response {
    let (Some(token), Some(settings)) = (session_cookie(&cookies), state.oidc.as_ref()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let digest = session_token_digest(token, &settings.session_secret);
    let user_id = match state.postgres.authenticate_user_session(&digest).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => {
            tracing::error!("failed to authenticate session revocation request");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    match state
        .postgres
        .revoke_user_session_by_id(user_id, session_id)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(_) => {
            tracing::error!("failed to revoke user session");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn valid_security_events_pagination(limit: i64, offset: i64) -> bool {
    (1..=100).contains(&limit) && (0..=10_000).contains(&offset)
}

#[derive(Deserialize)]
pub(crate) struct SecurityEventsQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

pub(crate) async fn oidc_security_events(
    State(state): State<crate::ingestion::AppState>,
    Query(query): Query<SecurityEventsQuery>,
    cookies: CookieJar,
) -> Response {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    if !valid_security_events_pagination(limit, offset) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let (Some(token), Some(settings)) = (session_cookie(&cookies), state.oidc.as_ref()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let digest = session_token_digest(token, &settings.session_secret);
    let user_id = match state.postgres.authenticate_user_session(&digest).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => {
            tracing::error!("failed to authenticate security event history request");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    match state
        .postgres
        .list_user_security_events(user_id, limit, offset)
        .await
    {
        Ok(events) => Json(events).into_response(),
        Err(_) => {
            tracing::error!("failed to list user security events");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub(crate) async fn oidc_me(
    State(state): State<crate::ingestion::AppState>,
    cookies: CookieJar,
) -> Response {
    let (Some(token), Some(settings)) = (session_cookie(&cookies), state.oidc.as_ref()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let digest = session_token_digest(token, &settings.session_secret);
    let user_id = match state.postgres.authenticate_user_session(&digest).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => {
            tracing::error!("failed to authenticate browser session");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let user = match state.postgres.get_oidc_user(user_id).await {
        Ok(Some(user)) => user,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => {
            tracing::error!("failed to load authenticated OIDC user");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let organizations = match state.postgres.list_user_organizations(user_id).await {
        Ok(organizations) => organizations,
        Err(_) => {
            tracing::error!("failed to load user organization memberships");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    axum::Json(serde_json::json!({
        "user": {
            "id": user.id,
            "email": user.email,
            "email_verified": user.email_verified,
            "display_name": user.display_name,
        },
        "organizations": organizations,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn oidc_settings() -> OidcSettings {
        OidcSettings {
            issuer: "https://id.example.test".into(),
            client_id: "aster-client".into(),
            client_secret: "client-secret".into(),
            redirect_uri: "https://aster.example.test/auth/callback".into(),
            session_secret: "01234567890123456789012345678901".into(),
        }
    }

    #[test]
    fn accepts_bearer_scheme_without_case_sensitivity() {
        for scheme in ["Bearer", "bearer", "BEARER", "bEaReR"] {
            let mut headers = HeaderMap::new();
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("{scheme} secret-token")).unwrap(),
            );

            assert_eq!(bearer_token(&headers), Some("secret-token"));
        }
    }

    #[test]
    fn rejects_missing_or_malformed_bearer_credentials() {
        for value in ["Basic secret-token", "Bearer ", "Bearer token with-spaces"] {
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, HeaderValue::from_str(value).unwrap());

            assert_eq!(bearer_token(&headers), None);
        }

        assert_eq!(bearer_token(&HeaderMap::new()), None);
    }

    #[test]
    fn constructs_discovery_url_with_issuer_path() {
        let mut settings = oidc_settings();
        settings.issuer = "https://id.example.test/tenant".into();
        assert_eq!(
            oidc_discovery_url(&settings).unwrap().as_str(),
            "https://id.example.test/tenant/.well-known/openid-configuration"
        );

        settings.issuer = "http://id.example.test".into();
        assert!(oidc_discovery_url(&settings).is_err());
    }

    #[test]
    fn validates_discovery_metadata_and_exact_issuer() {
        let settings = oidc_settings();
        let metadata = OidcProviderMetadata {
            issuer: settings.issuer.clone(),
            authorization_endpoint: Url::parse("https://id.example.test/authorize").unwrap(),
            token_endpoint: Url::parse("https://id.example.test/token").unwrap(),
            jwks_uri: Url::parse("https://id.example.test/jwks").unwrap(),
            response_types_supported: vec!["code".into()],
            id_token_signing_alg_values_supported: vec!["ES256".into()],
            code_challenge_methods_supported: vec!["S256".into()],
            token_endpoint_auth_methods_supported: Some(vec!["client_secret_basic".into()]),
        };
        assert!(validate_oidc_provider_metadata(&settings, &metadata).is_ok());

        let mut no_s256 = metadata.clone();
        no_s256.code_challenge_methods_supported = vec!["plain".into()];
        assert!(validate_oidc_provider_metadata(&settings, &no_s256).is_err());

        let mut no_es256 = metadata.clone();
        no_es256.id_token_signing_alg_values_supported = vec!["RS256".into()];
        assert!(validate_oidc_provider_metadata(&settings, &no_es256).is_err());

        let mut wrong_issuer = metadata.clone();
        wrong_issuer.issuer = "https://attacker.example.test".into();
        assert!(validate_oidc_provider_metadata(&settings, &wrong_issuer).is_err());

        let mut insecure_jwks = metadata;
        insecure_jwks.jwks_uri = Url::parse("http://id.example.test/jwks").unwrap();
        assert!(validate_oidc_provider_metadata(&settings, &insecure_jwks).is_err());
    }

    #[test]
    fn creates_authorization_code_request_with_s256_pkce() {
        let endpoint = Url::parse("https://id.example.test/authorize").unwrap();
        let request = build_oidc_authorization_request(&oidc_settings(), &endpoint).unwrap();
        let query: std::collections::HashMap<_, _> = request
            .authorization_url
            .query_pairs()
            .into_owned()
            .collect();

        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("aster-client")
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(query.get("state"), Some(&request.state));
        assert_eq!(query.get("nonce"), Some(&request.nonce));
        assert!(!query.contains_key("code_verifier"));
        assert_eq!(request.code_verifier.len(), 64);

        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(request.code_verifier.as_bytes()));
        assert_eq!(query.get("code_challenge"), Some(&expected));
    }

    #[test]
    fn rejects_insecure_or_ambiguous_authorization_endpoints() {
        let settings = oidc_settings();
        for endpoint in [
            "http://id.example.test/authorize",
            "https://user@id.example.test/authorize",
            "https://id.example.test/authorize#fragment",
        ] {
            let endpoint = Url::parse(endpoint).unwrap();
            assert!(build_oidc_authorization_request(&settings, &endpoint).is_err());
        }
    }

    #[test]
    fn verifies_kanidm_style_es256_id_token_and_rejects_tampering() {
        use ring::rand::SystemRandom;
        use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let key_pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
                .unwrap();
        let public_key = key_pair.public_key().as_ref();
        assert_eq!(public_key.len(), 65);
        let x = URL_SAFE_NO_PAD.encode(&public_key[1..33]);
        let y = URL_SAFE_NO_PAD.encode(&public_key[33..65]);
        let header = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(
                &serde_json::json!({"alg":"ES256","kid":"kanidm-key-1","typ":"JWT"}),
            )
            .unwrap(),
        );
        let claims = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({
                "iss":"https://idm.example.test/oauth2/openid/aster",
                "sub":"kanidm-subject",
                "aud":"aster-client",
                "exp":2_000_000_100_i64,
                "iat":2_000_000_000_i64,
                "nonce":"expected-nonce",
                "email":"user@example.test",
                "email_verified":true,
                "name":"Test User"
            }))
            .unwrap(),
        );
        let signing_input = format!("{header}.{claims}");
        let signature = key_pair.sign(&rng, signing_input.as_bytes()).unwrap();
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        );
        let jwks = serde_json::json!({
            "keys":[{
                "kty":"EC","crv":"P-256","kid":"kanidm-key-1","alg":"ES256","use":"sig",
                "x":x,"y":y
            }]
        });
        let mut settings = oidc_settings();
        settings.issuer = "https://idm.example.test/oauth2/openid/aster".into();

        let verified =
            verify_oidc_id_token(&token, &settings, "expected-nonce", &jwks, 2_000_000_050)
                .unwrap();
        assert_eq!(verified.sub, "kanidm-subject");
        assert_eq!(verified.email, "user@example.test");
        assert_eq!(verified.name.as_deref(), Some("Test User"));

        let tampered = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode([0_u8; 64]));
        assert!(
            verify_oidc_id_token(&tampered, &settings, "expected-nonce", &jwks, 2_000_000_050)
                .is_err()
        );
        assert!(
            verify_oidc_id_token(&token, &settings, "wrong-nonce", &jwks, 2_000_000_050).is_err()
        );
    }

    #[test]
    fn return_paths_cannot_redirect_away_from_aster() {
        assert!(safe_return_path("/"));
        assert!(safe_return_path("/?invitation_id=123&invitation_token=abc"));
        assert!(safe_return_path("/dashboard/projects"));
        for value in [
            "https://evil.example/",
            "//evil.example/",
            "/\\\\evil.example/",
            "/dashboard\\\\evil",
            "/dashboard\\r\\nLocation: https://evil.example",
        ] {
            assert!(!safe_return_path(value));
        }
    }

    #[test]
    fn session_mutation_origins_require_an_exact_allowlist_match() {
        let allowed = vec![
            "https://dashboard.example.test/".to_owned(),
            "tauri://localhost".to_owned(),
        ];
        assert!(origin_is_allowed(
            "https://dashboard.example.test",
            &allowed,
            None
        ));
        assert!(origin_is_allowed("tauri://localhost", &allowed, None));
        assert!(origin_is_allowed(
            "https://api.example.test",
            &[],
            Some("https://api.example.test")
        ));
        assert!(!origin_is_allowed(
            "https://dashboard.example.test.evil",
            &allowed,
            None
        ));
        assert!(!origin_is_allowed("null", &allowed, None));
    }

    #[test]
    fn session_mutations_require_an_explicit_origin() {
        let allowed = vec!["https://dashboard.example.test".to_owned()];
        let api_origin = Some("https://api.example.test");
        let is_allowed = |origin: Option<&str>| {
            origin.is_some_and(|value| origin_is_allowed(value, &allowed, api_origin))
        };

        assert!(!is_allowed(None));
        assert!(!is_allowed(Some("null")));
        assert!(!is_allowed(Some("https://attacker.example")));
        assert!(is_allowed(Some("https://dashboard.example.test")));
        assert!(is_allowed(Some("https://api.example.test")));
    }

    #[test]
    fn absolute_return_urls_must_match_an_allowed_origin() {
        let allowed = vec!["https://dashboard.example.test".to_owned()];
        assert!(safe_return_url(
            "https://dashboard.example.test/projects?tab=overview",
            &allowed,
            None
        ));
        assert!(safe_return_url(
            "https://api.example.test/projects",
            &[],
            Some("https://api.example.test")
        ));
        assert!(!safe_return_url(
            "https://evil.example/projects",
            &allowed,
            None
        ));
        assert!(!safe_return_url(
            "https://user@dashboard.example.test/projects",
            &allowed,
            None
        ));
        assert!(!safe_return_url(
            "https://dashboard.example.test/projects#fragment",
            &allowed,
            None
        ));
    }

    #[test]
    fn security_event_pagination_is_bounded() {
        assert!(valid_security_events_pagination(50, 0));
        assert!(valid_security_events_pagination(1, 10_000));
        assert!(!valid_security_events_pagination(0, 0));
        assert!(!valid_security_events_pagination(101, 0));
        assert!(!valid_security_events_pagination(50, -1));
        assert!(!valid_security_events_pagination(50, 10_001));
    }

    #[test]
    fn session_token_digest_is_bound_to_the_server_secret() {
        let first = session_token_digest("opaque-token", "01234567890123456789012345678901");
        let second = session_token_digest("opaque-token", "abcdefghijklmnopqrstuvwxyz123456");
        let third = session_token_digest("different-token", "01234567890123456789012345678901");
        assert_ne!(first, second);
        assert_ne!(first, third);
    }

    #[test]
    fn each_authorization_request_uses_fresh_transaction_secrets() {
        let endpoint = Url::parse("https://id.example.test/authorize").unwrap();
        let first = build_oidc_authorization_request(&oidc_settings(), &endpoint).unwrap();
        let second = build_oidc_authorization_request(&oidc_settings(), &endpoint).unwrap();

        assert_ne!(first.state, second.state);
        assert_ne!(first.nonce, second.nonce);
        assert_ne!(first.code_verifier, second.code_verifier);
    }
}
