pub mod hardware;
pub mod calculator;
pub mod http;
pub mod benchmark;
pub mod history;
pub mod report;
pub mod optimizer;
pub mod transaction;
pub mod rules;
pub mod update;
pub mod license;
pub mod endpoint;
pub mod tuning;
pub mod params;
pub const VERSION: &str = "0.1.0-alpha";

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
