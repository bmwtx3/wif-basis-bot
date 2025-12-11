//! Agentic Module
//!
//! Self-learning and adaptive features:
//! - Performance database (trade logging & metrics)
//! - Adaptive position sizing (Kelly criterion)
//! - Funding reversal detection
//! - Email alerts (SendGrid)
//! - Google Sheets reporting
//! - Self-optimizer (genetic algorithm parameter tuning)
//! - Self-healer (anomaly detection and correction)
//! - Threshold adjuster (autonomous threshold optimization)
//! - P&L feedback loop (auto-pause and diagnosis)
//! - Equity tracker (Kelly compounding with current equity)
//! - Leverage optimizer (profit-only leverage, DISABLED by default)

pub mod performance_db;
pub mod adaptive_sizing;
pub mod reversal_detector;
pub mod email_alerter;
pub mod sheets_reporter;
pub mod self_optimizer;
pub mod self_healer;
pub mod threshold_adjuster;
pub mod pnl_feedback;
pub mod equity_tracker;
pub mod leverage_optimizer;
pub mod profile_switcher;
pub mod bounds;

pub use performance_db::{PerformanceDb, TradeOutcome, PerformanceMetrics};
pub use adaptive_sizing::{AdaptiveSizer, SizingRecommendation};
pub use reversal_detector::{ReversalDetector, ReversalAlert, ReversalSeverity};
pub use email_alerter::{EmailAlerter, DailySummary, CriticalAlert, PositionSummary, HealthCheckReport, TradeSummary24h, CumulativeStats, AgenticStatus, DataFeedStatus, FeedStatus};
pub use sheets_reporter::{SheetsReporter, SheetRow, TradeRow, PerformanceRow, EventRow, PositionRow, FundingRow, AlertRow};
pub use self_optimizer::{SelfOptimizer, TradingParameters, OptimizationResult};
pub use self_healer::{SelfHealer, HealthStatus, is_valid_price, is_valid_funding_apr, is_valid_basis, clamp_funding_apr, safe_divide};
pub use threshold_adjuster::{ThresholdAdjuster, TradingThresholds, ThresholdAdjustment, OpportunityBlocker, MissedOpportunity};
pub use pnl_feedback::{PnlFeedback, PnlFeedbackStatus, DetectedIssue, RecentStats};
pub use equity_tracker::{EquityTracker, EquityState, EquitySafetyCaps};
pub use leverage_optimizer::{LeverageOptimizer, LeverageState, LeverageThresholds, LeverageLevelStats};
pub use profile_switcher::{ProfileSwitcher, SwitchReason, ProfileSwitchEvent, CurrentMetrics};
pub use bounds::{AgenticBounds, KellyBounds, LeverageBounds, StopLossBounds};
pub mod dashboard;
pub use dashboard::{DashboardWriter, DashboardStatus};

// Readiness checker for live trading
pub mod readiness_checker;
pub use readiness_checker::{ReadinessChecker, ReadinessState, ReadinessAssessment, CriterionResult};
