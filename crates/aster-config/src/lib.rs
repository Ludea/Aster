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
            cors_origins: value("ASTER_CORS_ORIGINS", "")
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(str::to_owned)
                .collect(),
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

        Ok(settings)
    }
}

fn value(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_owned())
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
        let origins = "https://lucle.example, http://localhost:3000, ,"
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();

        assert_eq!(
            origins,
            ["https://lucle.example", "http://localhost:3000"]
        );
    }
}
