//! Backtesting Module
//!
//! Comprehensive backtesting system with:
//! - Historical data fetching from Drift and price sources
//! - Parameter optimization via genetic algorithm
//! - Walk-forward validation
//! - Three scenario-based risk profiles
//! - Integration with live trading systems

pub mod data_fetcher;
pub mod engine;
pub mod optimizer;
pub mod profiles;

pub use data_fetcher::{DataFetcher, HistoricalDataPoint, FundingDataPoint};
pub use engine::{BacktestEngine, BacktestResult, BacktestConfig, TradeSimulation};
pub use optimizer::{ParameterOptimizer, OptimizationResult, ParameterSet};
pub use profiles::{RiskProfile, ProfileType, ProfileMetrics, load_profile, save_profile};
