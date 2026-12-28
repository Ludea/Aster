//! Runtime configuration loaded from environment variables.

use std::{env, error::Error, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub bind_addr: String,
    pub log_filter: String,
    pub postgres_url: String,
    pub clickhouse_url: String,
    pub clickhouse_user: String,
    pub clickhouse_password: String,
    pub cors_origins: Vec<String>,
    pub admin_token: String,
    pub geoip_database: Option<String>,
    pub trusted_proxies: Vec<String>,
    pub google_oauth_client_id: Option<String>,
    pub google_oauth_client_secret: Option<String>,
    pub google_oauth_refresh_token: Option<String>,
    pub email_api_key: Option<String>,
    pub email_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    variable: &'static str,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "environment variable {} cannot be empty",
            self.variable
        )
    }
}

impl Error for ConfigError {}

impl Settings {
    pub fn from_env() -> Result<Self, ConfigError> {
        let _ = dotenvy::dotenv();

        let settings = Self {
            bind_addr: value("ASTER_BIND_ADDR", "0.0.0.0:8080"),
            log_filter: value("ASTER_LOG_FILTER", "info"),
            postgres_url: value(
                "ASTER_POSTGRES_URL",
                "postgres://aster:aster@localhost:5432/aster",
            ),
            clickhouse_url: value("ASTER_CLICKHOUSE_URL", "http://localhost:8123"),
            clickhouse_user: value("ASTER_CLICKHOUSE_USER", "aster"),
            clickhouse_password: value("ASTER_CLICKHOUSE_PASSWORD", "aster"),
            cors_origins: parse_origins(&value("ASTER_CORS_ORIGINS", "")),
            admin_token: value("ASTER_ADMIN_TOKEN", ""),
            geoip_database: optional_value("ASTER_GEOIP_DATABASE"),
            trusted_proxies: parse_origins(&value("ASTER_TRUSTED_PROXIES", "")),
            google_oauth_client_id: optional_value("ASTER_GOOGLE_OAUTH_CLIENT_ID"),
            google_oauth_client_secret: optional_value("ASTER_GOOGLE_OAUTH_CLIENT_SECRET"),
            google_oauth_refresh_token: optional_value("ASTER_GOOGLE_OAUTH_REFRESH_TOKEN"),
            email_api_key: optional_value("ASTER_EMAIL_API_KEY"),
            email_from: optional_value("ASTER_EMAIL_FROM"),
        };

        for (variable, setting) in [
            ("ASTER_BIND_ADDR", settings.bind_addr.as_str()),
            ("ASTER_LOG_FILTER", settings.log_filter.as_str()),
            ("ASTER_POSTGRES_URL", settings.postgres_url.as_str()),
            ("ASTER_CLICKHOUSE_URL", settings.clickhouse_url.as_str()),
            ("ASTER_CLICKHOUSE_USER", settings.clickhouse_user.as_str()),
            (
                "ASTER_CLICKHOUSE_PASSWORD",
                settings.clickhouse_password.as_str(),
            ),
        ] {
            if setting.trim().is_empty() {
                return Err(ConfigError { variable });
            }
        }

        let google_values = [
            settings.google_oauth_client_id.is_some(),
            settings.google_oauth_client_secret.is_some(),
            settings.google_oauth_refresh_token.is_some(),
        ];
        if google_values.iter().any(|configured| *configured)
            && !google_values.iter().all(|configured| *configured)
        {
            return Err(ConfigError {
                variable: "ASTER_GOOGLE_OAUTH_CLIENT_ID, ASTER_GOOGLE_OAUTH_CLIENT_SECRET and ASTER_GOOGLE_OAUTH_REFRESH_TOKEN",
            });
        }

        if settings.email_api_key.is_some() != settings.email_from.is_some() {
            return Err(ConfigError {
                variable: "ASTER_EMAIL_API_KEY and ASTER_EMAIL_FROM",
            });
        }
        
        Ok(settings)
    }
}

fn optional_value(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn value(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn parse_origins(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_error_identifies_the_invalid_variable() {
        let error = ConfigError {
            variable: "ASTER_BIND_ADDR",
        };

        assert_eq!(
            error.to_string(),
            "environment variable ASTER_BIND_ADDR cannot be empty"
        );
    }

    #[test]
    fn cors_origins_are_split_trimmed_and_empty_values_are_ignored() {
        let origins = parse_origins("https://lucle.example, http://localhost:3000, ,");

        assert_eq!(origins, ["https://lucle.example", "http://localhost:3000"]);
    }
}
