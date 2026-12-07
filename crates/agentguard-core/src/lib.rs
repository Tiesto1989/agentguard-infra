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
pub mod catalog;
pub mod cost;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
