use axum::http::{HeaderMap, header::AUTHORIZATION};

pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;

    (scheme.eq_ignore_ascii_case("Bearer") && !token.is_empty() && !token.contains(' '))
        .then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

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
}
