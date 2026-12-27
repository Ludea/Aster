//! Shared domain types used across Aster services.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ServiceHealth {
    pub status: HealthStatus,
    pub service: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Healthy,
}

impl ServiceHealth {
    pub const fn api() -> Self {
        Self {
            status: HealthStatus::Healthy,
            service: "aster-api",
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_health_has_expected_identity() {
        let health = ServiceHealth::api();
        assert_eq!(health.status, HealthStatus::Healthy);
        assert_eq!(health.service, "aster-api");
    }
}
