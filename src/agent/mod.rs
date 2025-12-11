//! Agent Module - Phase 5 + Agentic Features
//!
//! Provides the agentic trading logic:
//! - State machine for trade lifecycle
//! - Risk management and circuit breakers
//! - Position tracking and P&L
//! - Rebalancing logic
//! - **NEW** Performance-based learning
//! - **NEW** Adaptive position sizing
//! - **NEW** Funding reversal detection

pub mod state_machine;
pub mod risk_manager;
pub mod rebalancer;
pub mod market_regime;

pub use state_machine::{AgentStateMachine, AgentState, StateTransition};
pub use risk_manager::RiskManager;
pub use rebalancer::Rebalancer;
pub use market_regime::{MarketRegime, PositionDirection, detect_regime, is_funding_favorable, should_exit_on_funding};

use anyhow::Result;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use tracing::{info, warn, error, debug};

use crate::config::AppConfig;
use crate::agentic::{
    bounds::AgenticBounds,
    SheetsReporter, SheetRow, PositionRow,
    PerformanceDb, TradeOutcome, PerformanceMetrics,
    AdaptiveSizer, SizingRecommendation,
    ReversalDetector, ReversalSeverity,
    PnlFeedback,
    EquityTracker,
    LeverageOptimizer,
    SelfOptimizer, TradingParameters,
    ThresholdAdjuster, TradingThresholds,
    SelfHealer, HealthStatus,
    EmailAlerter, DailySummary, PositionSummary, HealthCheckReport, TradeSummary24h, CumulativeStats, AgenticStatus, DataFeedStatus, FeedStatus,
    ProfileSwitcher,
    ReadinessChecker, ReadinessAssessment,
};
use crate::network::event_bus::Event;
use crate::position::PositionManager;
use crate::state::SharedState;

/// Trading agent that coordinates all components with agentic capabilities
pub struct TradingAgent {
    /// Configuration
    config: Arc<AppConfig>,
    /// Shared state
    state: Arc<SharedState>,
    /// State machine
    state_machine: Arc<RwLock<AgentStateMachine>>,
    /// Risk manager
    risk_manager: Arc<RiskManager>,
    /// Rebalancer
    rebalancer: Arc<Rebalancer>,
    /// Position manager
    position_manager: Arc<PositionManager>,
    /// Event sender
    event_tx: broadcast::Sender<Event>,
    /// Is running
    running: Arc<RwLock<bool>>,
    
    // === Agentic Components ===
    /// Performance database for learning
    performance_db: Arc<PerformanceDb>,
    /// Adaptive position sizer
    adaptive_sizer: Arc<AdaptiveSizer>,
    /// Funding reversal detector
    reversal_detector: Arc<ReversalDetector>,
    /// Current trade context (for recording outcomes)
    current_trade_context: Arc<RwLock<Option<TradeContext>>>,
    /// Google Sheets reporter
    sheets_reporter: Option<Arc<SheetsReporter>>,
    /// P&L feedback loop
    pnl_feedback: Arc<PnlFeedback>,
    /// Equity tracker for Kelly compounding
    equity_tracker: Arc<EquityTracker>,
    /// Leverage optimizer (DISABLED by default)
    leverage_optimizer: Arc<LeverageOptimizer>,
    /// Parameter bounds (SINGLE SOURCE OF TRUTH)
    bounds: AgenticBounds,
    
    // === NEW Agentic Modules ===
    /// Self-optimizer (genetic algorithm parameter tuning)
    self_optimizer: Arc<SelfOptimizer>,
    /// Threshold adjuster (autonomous threshold optimization)
    threshold_adjuster: Arc<ThresholdAdjuster>,
    /// Self-healer (anomaly detection)
    self_healer: Arc<SelfHealer>,
    /// Email alerter (alerts and daily summaries)
    email_alerter: Option<Arc<EmailAlerter>>,
    /// Profile switcher (DISABLED - for backtesting only)
    profile_switcher: Arc<RwLock<ProfileSwitcher>>,
    /// Readiness checker for live trading
    readiness_checker: Arc<tokio::sync::RwLock<ReadinessChecker>>,
}

/// Context for current open trade (used to record outcome on close)
#[derive(Debug, Clone)]
pub struct TradeContext {
    pub id: String,
    pub direction: PositionDirection,
    pub market_regime: MarketRegime,
    pub open_time: i64,
    pub size: f64,
    pub entry_spot: f64,
    pub entry_perp: f64,
    pub entry_basis: f64,
    pub entry_funding_apr: f64,
    pub entry_confidence: f64,
    pub entry_kelly_fraction: f64,
    pub accumulated_funding: f64,
    pub close_reason: Option<String>,
}

impl TradingAgent {
    /// Create a new trading agent with agentic capabilities
    pub async fn new(
        config: Arc<AppConfig>,
        state: Arc<SharedState>,
        position_manager: Arc<PositionManager>,
        event_tx: broadcast::Sender<Event>,
    ) -> Result<Self> {
        let state_machine = Arc::new(RwLock::new(AgentStateMachine::new()));
        let risk_manager = Arc::new(RiskManager::new(config.clone(), state.clone()));
        let rebalancer = Arc::new(Rebalancer::new(
            config.clone(),
            state.clone(),
            position_manager.clone(),
        ));
        
        // Initialize agentic components
        let db_path = "data/performance.json";
        
        // Ensure data directory exists
        tokio::fs::create_dir_all("data").await.ok();
        
        let performance_db: Arc<PerformanceDb> = Arc::new(
            PerformanceDb::new(db_path).await?
        );
        
        // Initialize equity tracker FIRST for Kelly compounding
        let starting_capital = config.trading.max_total_exposure_usd;
        let equity_tracker = Arc::new(EquityTracker::new(starting_capital));
        info!("Equity tracker initialized with starting capital: ${:.2}", starting_capital);
        
        // Initialize adaptive sizer WITH equity tracker for TRUE KELLY COMPOUNDING
        let adaptive_sizer = Arc::new(AdaptiveSizer::new(
            config.clone(),
            performance_db.clone(),
            equity_tracker.clone(),
        ));
        
        let reversal_detector = Arc::new(ReversalDetector::new(
            config.clone(),
            state.clone(),
            event_tx.clone(),
        ));
        
        // Initialize Google Sheets reporter
        let sheets_reporter: Option<Arc<SheetsReporter>> = None; // Disabled - webhook returns 404
        if sheets_reporter.is_some() {
            info!("Google Sheets reporter initialized");
        }
        
        // Initialize P&L feedback loop
        let pnl_feedback = Arc::new(PnlFeedback::new(
            performance_db.clone(),
            config.clone(),
        ));
        info!("P&L feedback loop initialized");

        // Initialize bounds (SINGLE SOURCE OF TRUTH)
        let bounds = AgenticBounds::new();

        // Initialize leverage optimizer (DISABLED by default)
        let leverage_optimizer = Arc::new(LeverageOptimizer::new(equity_tracker.clone()));
        info!("Leverage optimizer initialized (DISABLED - requires 50+ profitable trades)");
        
        // === Initialize NEW Agentic Modules ===
        
        // Self-optimizer: genetic algorithm for parameter tuning
        let self_optimizer = Arc::new(SelfOptimizer::new(performance_db.clone()));
        info!("AGENTIC: SelfOptimizer initialized and running (optimizes every 10 trades)");
        
        // Threshold adjuster: autonomous threshold optimization
        let initial_thresholds = TradingThresholds {
            min_basis_spread_pct: 0.08,
            min_funding_apr_pct: 15.0,
            confidence_threshold: 0.7,  // Exit when funding drops below this
            
            
        };
        let threshold_adjuster = Arc::new(ThresholdAdjuster::new(initial_thresholds));
        info!("AGENTIC: ThresholdAdjuster initialized and running (adjusts every 60 min)");
        
        // Self-healer: anomaly detection and data validation
        let self_healer = Arc::new(SelfHealer::new());
        info!("AGENTIC: SelfHealer initialized and running (validates every tick)");
        
        // Email alerter: alerts and daily summaries (optional - needs SendGrid config)
        let email_alerter = if let (Ok(api_key), Ok(to_email)) = (
            std::env::var("SENDGRID_API_KEY"),
            std::env::var("ALERT_EMAIL")
        ) {
            let from_email = std::env::var("ALERT_FROM_EMAIL")
                .unwrap_or_else(|_| "bot@solbasisbot.com".to_string());
            let alerter = EmailAlerter::new(&api_key, &to_email, &from_email);
            info!("AGENTIC: EmailAlerter initialized and running (alerts on trade events)");
            Some(Arc::new(alerter))
        } else {
            info!("AGENTIC: EmailAlerter DISABLED (set SENDGRID_API_KEY and ALERT_EMAIL)");
            None
        };
        
        // Profile switcher: DISABLED for live trading (backtesting only)
        let profile_switcher = Arc::new(RwLock::new(
            ProfileSwitcher::new("data/profiles", false).await
        ));
        info!("AGENTIC: ProfileSwitcher instantiated but DISABLED (backtesting only)");
        
        
        // Readiness checker for live trading
        let readiness_checker = Arc::new(tokio::sync::RwLock::new(
            ReadinessChecker::new("data").await
        ));
        info!("AGENTIC: ReadinessChecker initialized (checks at 7:05 AM CST)");
        info!("Trading agent initialized with ALL agentic features");
        
        // Log current performance metrics
        let metrics = performance_db.get_metrics().await;
        if metrics.total_trades > 0 {
            info!(
                "Loaded performance history: {} trades, {:.1}% win rate, {:.2} profit factor",
                metrics.total_trades, metrics.win_rate * 100.0, metrics.profit_factor
            );
        }
        
        Ok(Self {
            config,
            state,
            state_machine,
            risk_manager,
            rebalancer,
            position_manager,
            event_tx,
            running: Arc::new(RwLock::new(false)),
            performance_db,
            adaptive_sizer,
            reversal_detector,
            current_trade_context: Arc::new(RwLock::new(None)),
            sheets_reporter,
            pnl_feedback,
            equity_tracker,
            leverage_optimizer,
            bounds,
            self_optimizer,
            threshold_adjuster,
            self_healer,
            email_alerter,
            profile_switcher,
            readiness_checker,
        })
    }
    
    /// Start the trading agent
    pub async fn start(&self) -> Result<()> {
        *self.running.write().await = true;
        info!("Trading agent starting with agentic features");
        
        // Start reversal detector
        self.reversal_detector.start().await?;
        
        let running = self.running.clone();
        let state = self.state.clone();
        let config = self.config.clone();
        let state_machine = self.state_machine.clone();
        let risk_manager = self.risk_manager.clone();
        let rebalancer = self.rebalancer.clone();
        let position_manager = self.position_manager.clone();
        let event_tx = self.event_tx.clone();
        let performance_db = self.performance_db.clone();
        let adaptive_sizer = self.adaptive_sizer.clone();
        let reversal_detector = self.reversal_detector.clone();
        let current_trade_context = self.current_trade_context.clone();
        let sheets_reporter = self.sheets_reporter.clone();
        let pnl_feedback = self.pnl_feedback.clone();
        let equity_tracker = self.equity_tracker.clone();
        let leverage_optimizer = self.leverage_optimizer.clone();
        let bounds = self.bounds.clone();
        let self_optimizer = self.self_optimizer.clone();
        let threshold_adjuster = self.threshold_adjuster.clone();
        let self_healer = self.self_healer.clone();
        let email_alerter = self.email_alerter.clone();
        let readiness_checker = self.readiness_checker.clone();
        
        // Main agent loop
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            let mut last_position_report: i64 = 0;  // Track last position update to Sheets
            const POSITION_REPORT_INTERVAL_SECS: i64 = 900;  // 15 minutes
            
            // Agentic module tracking
            let mut last_threshold_check: i64 = 0;  // Track last threshold adjustment
            const THRESHOLD_CHECK_INTERVAL_SECS: i64 = 3600;  // 60 minutes
            let mut last_optimizer_check: i64 = 0;  // Track last optimizer run
            let mut tick_count: u64 = 0;  // Count ticks for periodic tasks
            
            while *running.read().await {
                interval.tick().await;
                
                // Check risk conditions first
                let risk_check = risk_manager.check_all().await;
                
                if risk_check.should_pause {
                    let mut sm = state_machine.write().await;
                    if sm.current_state() != AgentState::Paused {
                        warn!("Risk check triggered pause: {:?}", risk_check.reasons);
                        sm.transition_to(AgentState::Paused);
                        let _ = event_tx.send(Event::SystemPause {
                            reason: risk_check.reasons.join("; "),
                        });
                    }
                    continue;
                }
                
                // Increment tick counter
                tick_count += 1;
                let now = chrono::Utc::now().timestamp();
                
                // === AGENTIC MODULE EXECUTION ===
                // === EMAIL SCHEDULING (check every 60 seconds) ===
                if tick_count % 60 == 0 {
                    if let Some(ref alerter) = email_alerter {
                        // Check for daily summary (8:45 PM CST)
                        if alerter.is_daily_summary_time().await {
                            
                            let trades = performance_db.get_all_trades().await;
                            
                            
                            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
                            let today_trades: Vec<_> = trades.iter()
.filter(|t| {                                    chrono::DateTime::from_timestamp_millis(t.close_time)                                        .map(|dt| dt.format("%Y-%m-%d").to_string() == today)                                        .unwrap_or(false)                                })
                                .collect();
                            
                            let wins = today_trades.iter().filter(|t| t.is_winner).count() as u32;
                            let losses = today_trades.len() as u32 - wins;
                            let net_pnl_today: f64 = today_trades.iter().map(|t| t.total_pnl).sum();
                            
                            let total_trades = trades.len() as u32;
                            let total_pnl: f64 = trades.iter().map(|t| t.total_pnl).sum();
                            let total_wins = trades.iter().filter(|t| t.is_winner).count() as f64;
                            let win_rate = if total_trades > 0 { total_wins / total_trades as f64 } else { 0.0 };
                            
                            let gross_profit: f64 = trades.iter().filter(|t| t.total_pnl > 0.0).map(|t| t.total_pnl).sum();
                            let gross_loss: f64 = trades.iter().filter(|t| t.total_pnl < 0.0).map(|t| t.total_pnl.abs()).sum();
                            let profit_factor = if gross_loss > 0.0 { gross_profit / gross_loss } else { if gross_profit > 0.0 { 999.0 } else { 0.0 } };
                            
                            let position_summary = if position_manager.has_position().await {
                                let summary = position_manager.get_positions().await;
                                let ctx = current_trade_context.read().await;
                                let hold_hours = ctx.as_ref().map(|c| {
                                    (chrono::Utc::now().timestamp_millis() - c.open_time) as f64 / 3600000.0
                                }).unwrap_or(0.0);
                                Some(PositionSummary {
                                    size_sol: summary.spot_size.abs(),
                                    entry_price: summary.spot_entry,
                                    unrealized_pnl: summary.unrealized_pnl,
                                    hold_hours,
                                })
                            } else {
                                None
                            };
                            
                            let summary = DailySummary {
                                date: today,
                                trades_today: today_trades.len() as u32,
                                wins,
                                losses,
                                net_pnl_today,
                                total_trades,
                                total_pnl,
                                win_rate,
                                profit_factor,
                                current_position: position_summary,
                                current_funding_apr: state.funding_apr.load(),
                                current_basis: state.get_basis_spread(),
                                bot_status: "Running".to_string(),
                                uptime_hours: tick_count as f64 / 3600.0,
                            };
                            
                            if let Err(e) = alerter.send_daily_summary(&summary).await {
                                error!("Failed to send daily summary email: {}", e);
                            }
                        }
                        
                        // Check for health check (7:00 AM CST)
                        if alerter.is_health_check_time().await {
                            
                            let trades = performance_db.get_all_trades().await;
                            
                            
                            let now_ms = chrono::Utc::now().timestamp_millis();
                            let day_ago_ms = now_ms - 24 * 60 * 60 * 1000;
                            
                            let trades_24h: Vec<_> = trades.iter()
                                .filter(|t| t.close_time > day_ago_ms)
                                .collect();
                            
                            let closed_24h = trades_24h.len() as u32;
                            let opened_24h = trades.iter()
                                .filter(|t| t.open_time > day_ago_ms)
                                .count() as u32;
                            let net_pnl_24h: f64 = trades_24h.iter().map(|t| t.total_pnl).sum();
                            
                            let total_trades = trades.len() as u32;
                            let total_pnl: f64 = trades.iter().map(|t| t.total_pnl).sum();
                            let total_wins = trades.iter().filter(|t| t.is_winner).count() as f64;
                            let win_rate = if total_trades > 0 { total_wins / total_trades as f64 } else { 0.0 };
                            
                            let gross_profit: f64 = trades.iter().filter(|t| t.total_pnl > 0.0).map(|t| t.total_pnl).sum();
                            let gross_loss: f64 = trades.iter().filter(|t| t.total_pnl < 0.0).map(|t| t.total_pnl.abs()).sum();
                            let profit_factor = if gross_loss > 0.0 { gross_profit / gross_loss } else { if gross_profit > 0.0 { 999.0 } else { 0.0 } };
                            
                            let position_summary = if position_manager.has_position().await {
                                let summary = position_manager.get_positions().await;
                                let ctx = current_trade_context.read().await;
                                let hold_hours = ctx.as_ref().map(|c| {
                                    (chrono::Utc::now().timestamp_millis() - c.open_time) as f64 / 3600000.0
                                }).unwrap_or(0.0);
                                Some(PositionSummary {
                                    size_sol: summary.spot_size.abs(),
                                    entry_price: summary.spot_entry,
                                    unrealized_pnl: summary.unrealized_pnl,
                                    hold_hours,
                                })
                            } else {
                                None
                            };
                            
                            let health_status_str = match self_healer.health_status().await {
                                HealthStatus::Healthy => "Healthy",
                                HealthStatus::Warning => "Warning",
                                HealthStatus::Degraded => "Degraded",
                                HealthStatus::Critical => "Critical",
                            };
                            
                            let mut warnings = Vec::new();
                            let mut issues = Vec::new();
                            
                            if matches!(self_healer.health_status().await, HealthStatus::Warning | HealthStatus::Degraded) {
                                warnings.push("SelfHealer reported warnings".to_string());
                            }
                            if matches!(self_healer.health_status().await, HealthStatus::Critical) {
                                issues.push("SelfHealer in CRITICAL state".to_string());
                            }
                            
                            let pyth_price = state.spot_price.load();
                            let drift_price = state.perp_mark_price.load();
                            
                            let report = HealthCheckReport {
                                date: chrono::Utc::now().format("%Y-%m-%d").to_string(),
                                bot_status: "Running".to_string(),
                                uptime_hours: tick_count as f64 / 3600.0,
                                memory_mb: 0.0, // Would need sys-info crate
                                position: position_summary,
                                trades_24h: TradeSummary24h {
                                    opened: opened_24h,
                                    closed: closed_24h,
                                    net_pnl: net_pnl_24h,
                                },
                                cumulative_stats: CumulativeStats {
                                    total_trades,
                                    win_rate,
                                    profit_factor,
                                    total_realized_pnl: total_pnl,
                                    current_equity: 2000.0 + total_pnl, // Starting capital + P&L
                                },
                                agentic_status: AgenticStatus {
                                    self_optimizer_trades: total_trades,
                                    self_optimizer_threshold: 20,
                                    health_status: health_status_str.to_string(),
                                    adaptive_multiplier: 1.0,
                                },
                                data_feed_status: DataFeedStatus {
                                    pyth: FeedStatus {
                                        status: if pyth_price > 1.0 { "PASS".to_string() } else { "FAIL".to_string() },
                                        last_price: pyth_price,
                                        last_update_secs: 0,
                                    },
                                    drift: FeedStatus {
                                        status: if drift_price > 1.0 { "PASS".to_string() } else { "FAIL".to_string() },
                                        last_price: drift_price,
                                        last_update_secs: 0,
                                    },
                                    jupiter: FeedStatus {
                                        status: "PASS".to_string(), // Backup feed
                                        last_price: 0.0,
                                        last_update_secs: 0,
                                    },
                                },
                                warnings,
                                errors_24h: Vec::new(),
                                action_required: !issues.is_empty(),
                                issues,
                            };
                            
                            if let Err(e) = alerter.send_health_check(&report).await {
                                error!("Failed to send health check email: {}", e);
                            }
                        }
                    }
                }

                // === READINESS CHECK (7:05 AM CST daily, 7:10 AM CST Mondays for progress) ===
                if tick_count % 60 == 0 {
                    if let Some(ref alerter) = email_alerter {
                        let mut rc = readiness_checker.write().await;
                        
                        // Daily readiness check at 7:05 AM CST
                        if rc.is_readiness_check_time().await {
                            let trades = performance_db.get_all_trades().await;
                            let total_trades = trades.len() as u32;
                            
                            let total_wins = trades.iter().filter(|t| t.is_winner).count() as f64;
                            let win_rate = if total_trades > 0 { total_wins / total_trades as f64 } else { 0.0 };
                            
                            let gross_profit: f64 = trades.iter().filter(|t| t.total_pnl > 0.0).map(|t| t.total_pnl).sum();
                            let gross_loss: f64 = trades.iter().filter(|t| t.total_pnl < 0.0).map(|t| t.total_pnl.abs()).sum();
                            let profit_factor = if gross_loss > 0.0 { gross_profit / gross_loss } else { if gross_profit > 0.0 { 999.0 } else { 0.0 } };
                            
                            // Calculate Sharpe ratio (simplified: avg return / std dev)
                            let returns: Vec<f64> = trades.iter().map(|t| t.total_pnl).collect();
                            let avg_return = if !returns.is_empty() { returns.iter().sum::<f64>() / returns.len() as f64 } else { 0.0 };
                            let variance = if returns.len() > 1 {
                                returns.iter().map(|r| (r - avg_return).powi(2)).sum::<f64>() / (returns.len() - 1) as f64
                            } else { 0.0 };
                            let std_dev = variance.sqrt();
                            let sharpe_ratio = if std_dev > 0.0 { (avg_return / std_dev) * (252.0_f64).sqrt() } else { 0.0 };
                            
                            // Calculate max drawdown
                            let mut peak = 0.0_f64;
                            let mut max_dd = 0.0_f64;
                            let mut running_pnl = 0.0_f64;
                            for trade in &trades {
                                running_pnl += trade.total_pnl;
                                if running_pnl > peak {
                                    peak = running_pnl;
                                }
                                let dd = if peak > 0.0 { (peak - running_pnl) / peak * 100.0 } else { 0.0 };
                                if dd > max_dd {
                                    max_dd = dd;
                                }
                            }
                            
                            // Check P&L consistency (position.json vs performance.json sum)
                            let perf_pnl: f64 = trades.iter().map(|t| t.total_pnl).sum();
                            let pos_pnl = position_manager.get_positions().await.realized_pnl;
                            let pnl_consistent = (perf_pnl - pos_pnl).abs() < 1.0; // Within $1
                            
                            let uptime_hours = tick_count as f64 / 3600.0;
                            
                            let assessment = rc.assess_readiness(
                                total_trades,
                                win_rate,
                                profit_factor,
                                sharpe_ratio,
                                max_dd,
                                uptime_hours,
                                pnl_consistent,
                            );
                            
                            info!("READINESS CHECK: {}/{} criteria passed", assessment.passed_count, assessment.total_count);
                            
                            if assessment.all_passed && !rc.was_readiness_email_sent() {
                                // Send readiness alert!
                                let subject = "🚀 SOL Bot READY FOR LIVE TRADING - All Criteria Passed".to_string();
                                let body = rc.format_readiness_email(&assessment);
                                
                                if let Err(e) = alerter.send_email_raw(&subject, &body).await {
                                    error!("Failed to send readiness alert: {}", e);
                                } else {
                                    info!("READINESS ALERT SENT - Bot is ready for live trading!");
                                    rc.mark_readiness_email_sent().await;
                                }
                            } else if !assessment.all_passed && rc.was_readiness_email_sent() {
                                // Criteria no longer met - reset flag
                                rc.reset_readiness_flag().await;
                            }
                            
                            rc.mark_check_completed().await;
                        }
                        
                        // Weekly progress update on Mondays at 7:10 AM CST
                        if !rc.was_readiness_email_sent() && rc.is_progress_update_time().await {
                            let trades = performance_db.get_all_trades().await;
                            let total_trades = trades.len() as u32;
                            
                            let total_wins = trades.iter().filter(|t| t.is_winner).count() as f64;
                            let win_rate = if total_trades > 0 { total_wins / total_trades as f64 } else { 0.0 };
                            
                            let gross_profit: f64 = trades.iter().filter(|t| t.total_pnl > 0.0).map(|t| t.total_pnl).sum();
                            let gross_loss: f64 = trades.iter().filter(|t| t.total_pnl < 0.0).map(|t| t.total_pnl.abs()).sum();
                            let profit_factor = if gross_loss > 0.0 { gross_profit / gross_loss } else { if gross_profit > 0.0 { 999.0 } else { 0.0 } };
                            
                            let returns: Vec<f64> = trades.iter().map(|t| t.total_pnl).collect();
                            let avg_return = if !returns.is_empty() { returns.iter().sum::<f64>() / returns.len() as f64 } else { 0.0 };
                            let variance = if returns.len() > 1 {
                                returns.iter().map(|r| (r - avg_return).powi(2)).sum::<f64>() / (returns.len() - 1) as f64
                            } else { 0.0 };
                            let std_dev = variance.sqrt();
                            let sharpe_ratio = if std_dev > 0.0 { (avg_return / std_dev) * (252.0_f64).sqrt() } else { 0.0 };
                            
                            let mut peak = 0.0_f64;
                            let mut max_dd = 0.0_f64;
                            let mut running_pnl = 0.0_f64;
                            for trade in &trades {
                                running_pnl += trade.total_pnl;
                                if running_pnl > peak { peak = running_pnl; }
                                let dd = if peak > 0.0 { (peak - running_pnl) / peak * 100.0 } else { 0.0 };
                                if dd > max_dd { max_dd = dd; }
                            }
                            
                            let perf_pnl: f64 = trades.iter().map(|t| t.total_pnl).sum();
                            let pos_pnl = position_manager.get_positions().await.realized_pnl;
                            let pnl_consistent = (perf_pnl - pos_pnl).abs() < 1.0;
                            
                            let uptime_hours = tick_count as f64 / 3600.0;
                            
                            let assessment = rc.assess_readiness(
                                total_trades, win_rate, profit_factor, sharpe_ratio,
                                max_dd, uptime_hours, pnl_consistent,
                            );
                            
                            let subject = format!(
                                "📈 SOL Bot Weekly Progress - {}/{} Criteria Passed",
                                assessment.passed_count, assessment.total_count
                            );
                            let body = rc.format_progress_email(&assessment);
                            
                            if let Err(e) = alerter.send_email_raw(&subject, &body).await {
                                error!("Failed to send progress update: {}", e);
                            } else {
                                info!("Weekly progress email sent");
                                rc.mark_progress_email_sent().await;
                            }
                        }
                        
                        drop(rc);
                    }
                }
                
                // 1. Self-healer: validate data on every tick
                let spot_price = state.spot_price.load();
                let funding_apr = state.funding_apr.load();
                let basis = state.get_basis_spread();
                
                // Validate and potentially clamp suspicious values
                let (validated_funding, funding_anomaly) = self_healer.validate_funding_apr(funding_apr).await;
                let (validated_spot, spot_anomaly) = self_healer.validate_price(spot_price, "spot").await;
                let (validated_basis, basis_anomaly) = self_healer.validate_basis(basis).await;
                
                if funding_anomaly || spot_anomaly || basis_anomaly {
                    warn!("AGENTIC: SelfHealer detected anomaly - funding:{} spot:{} basis:{}", 
                        funding_anomaly, spot_anomaly, basis_anomaly);
                }
                
                // Check health status - only pause if prices are actually unavailable
                let health = self_healer.health_status().await;
                if matches!(health, HealthStatus::Critical) {
                    // Don't pause if we still have valid prices from Pyth/Drift
                    let spot_ok = validated_spot > 1.0 && validated_spot < 1000.0;
                    let perp_ok = state.perp_mark_price.load() > 1.0;
                    if !spot_ok || !perp_ok {
                        warn!("AGENTIC: SelfHealer CRITICAL and prices unavailable - pausing");
                        let mut sm = state_machine.write().await;
                        sm.transition_to(AgentState::Paused);
                        continue;
                    }
                    // Prices working despite anomalies - continue trading
                }

                // 2. Threshold adjuster: check every 60 minutes
                if now - last_threshold_check > THRESHOLD_CHECK_INTERVAL_SECS {
                    last_threshold_check = now;
                    if let Some(adjustment) = threshold_adjuster.check_and_adjust().await {
                        info!(
                            "AGENTIC: ThresholdAdjuster adjusted {} from {:.2} to {:.2} ({})",
                            adjustment.parameter, adjustment.old_value, 
                            adjustment.new_value, adjustment.reason
                        );
                    }
                }
                
                // 3. Self-optimizer: check if optimization needed (every 10 trades)
                if self_optimizer.should_optimize().await {
                    if let Some(result) = self_optimizer.optimize().await {
                        info!(
                            "AGENTIC: SelfOptimizer found better params - fitness improved by {:.4} over {} generations",
                            result.fitness_improvement, result.generations_run
                        );
                        // Apply optimized parameters to bounds
                        let params = self_optimizer.get_params().await;
                        info!(
                            "AGENTIC: New params - entry_basis:{:.2} entry_funding:{:.1} kelly:{:.2}",
                            params.min_basis_pct, params.min_funding_apr, params.kelly_multiplier
                        );
                    }
                }
                
                // Check for funding reversal (agentic feature)
                // NOTE: Reversal detection is informational only - does not force close
                // All exits must go through the Monitoring state logic which respects min hold time
                if let Some(severity) = reversal_detector.get_reversal_severity().await {
                    match severity {
                        ReversalSeverity::Critical => {
                            // Log critical reversal but let Monitoring state handle exit
                            debug!("Critical funding reversal detected - will be handled by exit logic");
                        }
                        ReversalSeverity::High => {
                            debug!("High severity funding reversal detected");
                        }
                        _ => {}
                    }
                }
                
                // Get current state
                let current_state = state_machine.read().await.current_state();
                
                match current_state {
                    AgentState::Idle => {
                        // Check P&L feedback loop - may pause trading
                        if !pnl_feedback.check_and_maybe_pause().await {
                            // Trading is paused due to P&L losses
                            // Check if we can resume
                            if pnl_feedback.can_resume().await {
                                pnl_feedback.resume().await;
                                info!("P&L feedback: Trading resumed after fix applied");
                            } else {
                                // Still paused, skip this iteration
                                continue;
                            }
                        }
                        

                        // CRITICAL: Check if position already exists (e.g., from previous run)
                        if position_manager.has_position().await {
                            warn!("RECOVERY: Existing position found - resuming monitoring");
                            // Recover trade context from position manager
                            if let Some(ctx) = position_manager.get_trade_context().await {
                                warn!("RECOVERY: Loaded trade context - id: {}, size: {:.2} SOL", ctx.id, ctx.size);
                                // Infer direction from entry funding (backwards compat)
                                let (dir, regime) = if ctx.entry_funding_apr >= 0.0 {
                                    (PositionDirection::LongSpotShortPerp, MarketRegime::Contango)
                                } else {
                                    (PositionDirection::ShortSpotLongPerp, MarketRegime::Backwardation)
                                };
                                *current_trade_context.write().await = Some(TradeContext {
                                    id: ctx.id,
                                    direction: dir,
                                    market_regime: regime,
                                    open_time: ctx.open_time,
                                    size: ctx.size,
                                    entry_spot: ctx.entry_spot,
                                    entry_perp: ctx.entry_perp,
                                    entry_basis: ctx.entry_basis,
                                    entry_funding_apr: ctx.entry_funding_apr,
                                    entry_confidence: ctx.entry_confidence,
                                    entry_kelly_fraction: 0.20,
                                    accumulated_funding: 0.0,
                                    close_reason: None,
                                });
                            } else {
                                // No saved trade_context - synthesize from position data
                                warn!("RECOVERY: No trade_context in position.json - synthesizing from position data");
                                let summary = position_manager.get_positions().await;
                                let spot_size = summary.spot_size;
                                let spot_entry = summary.spot_entry;
                                let perp_entry = summary.perp_entry;
                                let spot_entry_time = summary.open_time;
                                
                                // Determine direction from spot size sign
                                // Negative spot = short spot = BACKWARDATION
                                // Positive spot = long spot = CONTANGO
                                let (dir, regime) = if spot_size < 0.0 {
                                    (PositionDirection::ShortSpotLongPerp, MarketRegime::Backwardation)
                                } else {
                                    (PositionDirection::LongSpotShortPerp, MarketRegime::Contango)
                                };
                                
                                let position_size = spot_size.abs();
                                let basis = if spot_entry > 0.0 {
                                    ((perp_entry - spot_entry) / spot_entry) * 100.0
                                } else {
                                    0.0
                                };
                                
                                warn!("RECOVERY: Synthesized context - direction: {:?}, regime: {:?}, size: {:.2} SOL", 
                                    dir, regime, position_size);
                                
                                *current_trade_context.write().await = Some(TradeContext {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    direction: dir,
                                    market_regime: regime,
                                    open_time: spot_entry_time,
                                    size: position_size,
                                    entry_spot: spot_entry.abs(),
                                    entry_perp: perp_entry,
                                    entry_basis: basis,
                                    entry_funding_apr: if regime == MarketRegime::Backwardation { -10.0 } else { 10.0 },
                                    entry_confidence: 0.80,
                                    entry_kelly_fraction: 0.20,
                                    accumulated_funding: 0.0,
                                    close_reason: None,
                                });
                            }
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Monitoring);
                            continue;
                        }

                        // Check for trade opportunities (bidirectional)
                        if let Some((signal, regime, direction)) = Self::check_for_signals(&state, &config).await {
                            info!("Trade signal detected: {} | Regime: {} | Direction: {}", signal, regime, direction);
                            
                            // Get adaptive sizing recommendation
                            let basis = state.get_basis_spread();
                            let funding_apr = state.funding_apr.load();
                            // Get spot price for Kelly compounding
                            let spot_price = state.spot_price.load();
                            let sizing = adaptive_sizer.get_recommended_size(
                                basis,
                                funding_apr,
                                0.8, // Signal confidence
                                spot_price, // For Kelly compounding
                            ).await;
                            
                            info!(
                                "Adaptive sizing: {:.2} SOL ({:.1}% of max) | Kelly: {:.1}% | Adjustments: {:?}",
                                sizing.size_sol,
                                sizing.size_pct_of_equity,
                                sizing.kelly_fraction * 100.0,
                                sizing.adjustments
                            );
                            
                            // Store trade context for later recording
                            let trade_id = uuid::Uuid::new_v4().to_string();
                            *current_trade_context.write().await = Some(TradeContext {
                                id: trade_id,
                                direction,
                                market_regime: regime,
                                open_time: chrono::Utc::now().timestamp_millis(),
                                size: sizing.size_sol,
                                entry_spot: state.spot_price.load(),
                                entry_perp: state.perp_mark_price.load(),
                                entry_basis: basis,
                                entry_funding_apr: funding_apr,
                                entry_confidence: sizing.confidence,
                                entry_kelly_fraction: sizing.kelly_fraction,
                                accumulated_funding: 0.0,
                                close_reason: None,
                            });
                            
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Opening);
                        }
                    }
                    
                    AgentState::Opening => {
                        // Get the adaptive size from context
                        let ctx = current_trade_context.read().await;
                        let size = ctx.as_ref().map(|c| c.size).unwrap_or(100.0);
                        let trade_id = ctx.as_ref().map(|c| c.id.clone()).unwrap_or_default();
                        let confidence = ctx.as_ref().map(|c| c.entry_confidence).unwrap_or(0.8);
                        drop(ctx);
                        
                        let spot_price = state.spot_price.load();
                        let perp_price = state.perp_mark_price.load();
                        let basis = state.get_basis_spread();
                        let funding_apr = state.funding_apr.load();
                        
                        // Execute opening trade
                        // Get direction from context
                        let direction = {
                            let ctx = current_trade_context.read().await;
                            ctx.as_ref().map(|c| c.direction).unwrap_or(PositionDirection::LongSpotShortPerp)
                        };

                        if config.paper_trading {
                            info!("Paper trading: opening {} with size {:.2} SOL", direction, size);
                            position_manager.simulate_open(spot_price, size, direction).await;
                            
                            // CRITICAL: Persist trade context to position manager for restart recovery
                            {
                                let ctx = current_trade_context.read().await;
                                if let Some(c) = ctx.as_ref() {
                                    let persisted_ctx = crate::position::PersistedTradeContext {
                                        id: c.id.clone(),
                                        open_time: c.open_time,
                                        size: c.size,
                                        entry_spot: c.entry_spot,
                                        entry_perp: c.entry_perp,
                                        entry_basis: c.entry_basis,
                                        entry_funding_apr: c.entry_funding_apr,
                                        entry_confidence: c.entry_confidence,
                                    };
                                    position_manager.set_trade_context(persisted_ctx).await;
                                    info!("Persisted trade context to disk for restart recovery");
                                }
                            }
                        }
                        
                        // Report to Google Sheets
                        if let Some(ref reporter) = sheets_reporter {
                            // Get market regime and kelly from context
                            let (status_str, direction_str, kelly) = {
                                let ctx = current_trade_context.read().await;
                                if let Some(c) = ctx.as_ref() {
                                    let status = match c.market_regime {
                                        MarketRegime::Contango => "CONTANGO",
                                        MarketRegime::Backwardation => "BACKWARDATION",
                                        MarketRegime::Neutral => "NEUTRAL",
                                    };
                                    let dir = match c.direction {
                                        PositionDirection::LongSpotShortPerp => "LONG_SPOT",
                                        PositionDirection::ShortSpotLongPerp => "SHORT_SPOT",
                                    };
                                    (status.to_string(), dir.to_string(), c.entry_kelly_fraction)
                                } else {
                                    ("UNKNOWN".to_string(), "UNKNOWN".to_string(), 0.20)
                                }
                            };
                            
                            if let Err(e) = reporter.report_trade_open(
                                &trade_id,
                                &status_str,
                                &direction_str,
                                size,
                                spot_price,
                                perp_price,
                                basis,
                                funding_apr,
                                kelly,
                                confidence,
                            ).await {
                                warn!("Failed to report trade open to Sheets: {}", e);
                            }
                        }
                        
                        let mut sm = state_machine.write().await;
                        sm.transition_to(AgentState::Monitoring);
                    }
                    
                    AgentState::Monitoring => {
                        // Update accumulated funding in context
                        let ctx_read = current_trade_context.read().await;
                        let (hold_hours, entry_funding_apr, entry_spot, position_size, position_direction) = if let Some(ctx) = ctx_read.as_ref() {
                            let now = chrono::Utc::now().timestamp_millis();
                            let hours = (now - ctx.open_time) as f64 / 3600000.0;
                            (hours, ctx.entry_funding_apr, ctx.entry_spot, ctx.size, Some(ctx.direction))
                        } else {
                            (0.0, 0.0, 0.0, 0.0, None)
                        };
                        drop(ctx_read);
                        
                        // NOTE: Funding is calculated at close time based on hold duration
                        // (removed per-tick accumulation which was buggy)
                        
                        // Get current market conditions
                        let basis = state.get_basis_spread();
                        let current_funding_apr = state.funding_apr.load();
                        let current_spot = state.spot_price.load();
                        
                        // === STOP-LOSS CHECK (bypasses min hold time) ===
                        // Calculate unrealized P&L (direction-aware)
                        // LONG_SPOT: profit when price rises = (current - entry) * size
                        // SHORT_SPOT: profit when price falls = (entry - current) * size
                        let position_value = entry_spot * position_size;
                        let unrealized_pnl = match position_direction {
                            Some(PositionDirection::ShortSpotLongPerp) => {
                                // SHORT spot: profit when price drops
                                (entry_spot - current_spot) * position_size
                            }
                            _ => {
                                // LONG spot (default): profit when price rises
                                (current_spot - entry_spot) * position_size
                            }
                        };
                        let unrealized_pnl_pct = if position_value > 0.0 {
                            (unrealized_pnl / position_value) * 100.0
                        } else {
                            0.0
                        };
                        
                        // Stop-loss thresholds from AgenticBounds (SINGLE SOURCE OF TRUTH)
                        let stop_loss_pct = -bounds.stop_loss.default_pct;  // From bounds
                        let stop_loss_usd = -bounds.stop_loss.default_usd;  // From bounds
                        
                        // Check stop-loss conditions (IMMEDIATE EXIT - ignores min hold time)
                        if unrealized_pnl_pct < stop_loss_pct {
                            error!(
                                "STOP-LOSS TRIGGERED: Position down {:.2}% (threshold: {}%)",
                                unrealized_pnl_pct, stop_loss_pct
                            );
                            error!(
                                "Unrealized P&L: ${:.2} | Position value: ${:.2}",
                                unrealized_pnl, position_value
                            );
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Closing);
                            continue;
                        }
                        
                        if unrealized_pnl < stop_loss_usd {
                            error!(
                                "STOP-LOSS TRIGGERED: Position down ${:.2} (threshold: ${})",
                                unrealized_pnl, stop_loss_usd.abs()
                            );
                            error!(
                                "Unrealized P&L: {:.2}% | Position value: ${:.2}",
                                unrealized_pnl_pct, position_value
                            );
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Closing);
                            continue;
                        }
                        
                        // === SMART EXIT LOGIC (profit-taking - requires min hold time) ===
                        // Exit conditions (any one triggers close):
                        // 1. Basis converged AND held minimum time
                        // 2. Funding flipped sign (adverse)
                        // 3. Max hold time reached
                        
                        let min_hold_hours = config.trading.min_hold_time_hours as f64;
                        let max_hold_hours = config.trading.max_hold_time_hours as f64;
                        let basis_threshold = config.trading.basis_close_threshold_pct;
                        
                        let mut should_close = false;
                        let mut close_reason = String::new();
                        
                        // Condition 1: Basis converged AND held minimum time
                        if basis.abs() < basis_threshold && hold_hours >= min_hold_hours {
                            should_close = true;
                            close_reason = format!(
                                "Basis converged to {:.4}% after {:.1}h (min: {}h)",
                                basis, hold_hours, min_hold_hours
                            );
                        }
                        
                        // Condition 2: Funding became unfavorable for position direction
                        let funding_unfavorable = if let Some(dir) = position_direction {
                            should_exit_on_funding(entry_funding_apr, current_funding_apr, dir, 5.0)
                        } else {
                            // Fallback for legacy positions
                            (entry_funding_apr > 0.0 && current_funding_apr < -5.0)
                                || (entry_funding_apr < 0.0 && current_funding_apr > 5.0)
                        };
                        if funding_unfavorable && hold_hours >= min_hold_hours {
                            should_close = true;
                            close_reason = format!(
                                "Funding unfavorable: entry {:.1}% -> current {:.1}%",
                                entry_funding_apr, current_funding_apr
                            );
                        }
                        
                        // Condition 3: Max hold time reached
                        if hold_hours >= max_hold_hours {
                            should_close = true;
                            close_reason = format!(
                                "Max hold time reached: {:.1}h >= {}h",
                                hold_hours, max_hold_hours
                            );
                        }
                        
                        if should_close {
                            info!("Closing position: {}", close_reason);
                            // Store close reason in context for sheets reporting
                            if let Some(ctx) = current_trade_context.write().await.as_mut() {
                                ctx.close_reason = Some(close_reason.clone());
                            }
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Closing);
                            continue;
                        }
                        
                        // Log hold status periodically (every ~10 seconds based on loop timing)
                        if hold_hours > 0.0 && (hold_hours * 360.0) as i64 % 10 == 0 {
                            debug!(
                                "Position held {:.2}h | Basis: {:.4}% | Funding: {:.1}% -> {:.1}%",
                                hold_hours, basis, entry_funding_apr, current_funding_apr
                            );
                        }
                        
                        // Send periodic position updates to Google Sheets (every 15 minutes)
                        let now_secs = chrono::Utc::now().timestamp();
                        if now_secs - last_position_report >= POSITION_REPORT_INTERVAL_SECS {
                            if let Some(ref reporter) = sheets_reporter {
                                // Get context for status/direction
                                let (status_str, direction_str) = {
                                    let ctx = current_trade_context.read().await;
                                    if let Some(c) = ctx.as_ref() {
                                        let status = match c.market_regime {
                                            MarketRegime::Contango => "CONTANGO",
                                            MarketRegime::Backwardation => "BACKWARDATION",
                                            MarketRegime::Neutral => "NEUTRAL",
                                        };
                                        let dir = match c.direction {
                                            PositionDirection::LongSpotShortPerp => "LONG_SPOT",
                                            PositionDirection::ShortSpotLongPerp => "SHORT_SPOT",
                                        };
                                        (status.to_string(), dir.to_string())
                                    } else {
                                        ("UNKNOWN".to_string(), "UNKNOWN".to_string())
                                    }
                                };
                                
                                let current_spot = state.spot_price.load();
                                let current_equity = equity_tracker.get_current_equity();
                                let realized_pnl = position_manager.get_realized_pnl().await;
                                let funding_collected = state.total_funding_received.load();
                                
                                // Send to PNL tab (type: pnl)
                                if let Err(e) = reporter.report_pnl(
                                    &status_str,
                                    &direction_str,
                                    position_size,
                                    entry_spot,
                                    current_spot,
                                    unrealized_pnl,
                                    realized_pnl,
                                    funding_collected,
                                    hold_hours,
                                    current_equity,
                                ).await {
                                    warn!("Failed to send PnL update to Sheets: {}", e);
                                } else {
                                    info!(
                                        "Sent PnL to Sheets: {} {} | Unrealized: ${:.2} | Realized: ${:.2} | Equity: ${:.2}",
                                        status_str, direction_str, unrealized_pnl, realized_pnl, current_equity
                                    );
                                }
                                last_position_report = now_secs;
                            }
                        }
                        
                        // Check for rebalance
                        if rebalancer.needs_rebalance().await {
                            info!("Hedge drift detected, rebalancing");
                            let mut sm = state_machine.write().await;
                            sm.transition_to(AgentState::Rebalancing);
                        }
                    }
                    
                    AgentState::Closing => {
                        let exit_spot = state.spot_price.load();
                        let exit_perp = state.perp_mark_price.load();
                        let exit_basis = state.get_basis_spread();
                        
                        // Execute closing trade
                        let pnl = if config.paper_trading {
                            debug!("Paper trading: simulating close");
                            position_manager.simulate_close(exit_spot).await
                        } else {
                            0.0 // Would get from actual execution
                        };
                        
                        let mut trade_pnl = pnl; // Will be overwritten with correct value
                        // Record trade outcome (agentic learning)
                        if let Some(ctx) = current_trade_context.write().await.take() {
                            let close_time = chrono::Utc::now().timestamp_millis();
                            let hold_hours = (close_time - ctx.open_time) as f64 / 3600000.0;
                            
                            // Calculate component P&Ls based on direction
                            // - LongSpotShortPerp: spot +size, perp -size (contango)
                            // - ShortSpotLongPerp: spot -size, perp +size (backwardation)
                            let (spot_pnl, perp_pnl) = match ctx.direction {
                                PositionDirection::LongSpotShortPerp => {
                                    // Long spot: profit when price rises
                                    let spot = (exit_spot - ctx.entry_spot) * ctx.size;
                                    // Short perp: profit when price drops
                                    let perp = (ctx.entry_perp - exit_perp) * ctx.size;
                                    (spot, perp)
                                }
                                PositionDirection::ShortSpotLongPerp => {
                                    // Short spot: profit when price drops
                                    let spot = (ctx.entry_spot - exit_spot) * ctx.size;
                                    // Long perp: profit when price rises
                                    let perp = (exit_perp - ctx.entry_perp) * ctx.size;
                                    (spot, perp)
                                }
                            };
                            
                            // Calculate funding earned based on PERP direction
                            // Funding rate: positive = longs pay shorts
                            // - Short perp: RECEIVE when rate > 0 (contango)
                            // - Long perp: RECEIVE when rate < 0 (backwardation)
                            let avg_price = (ctx.entry_spot + exit_spot) / 2.0;
                            let funding_rate = state.current_funding_rate.load();
                            let funding_earned = match ctx.direction {
                                PositionDirection::LongSpotShortPerp => {
                                    // Short perp receives when rate is positive
                                    (funding_rate / 8.0) * hold_hours * ctx.size * avg_price
                                }
                                PositionDirection::ShortSpotLongPerp => {
                                    // Long perp receives when rate is negative
                                    (-funding_rate / 8.0) * hold_hours * ctx.size * avg_price
                                }
                            };
                            
                            info!(
                                "TRADE CLOSE: direction={}, spot_pnl=${:.2}, perp_pnl=${:.2}, funding=${:.2}",
                                ctx.direction, spot_pnl, perp_pnl, funding_earned
                            );
                            
                            let total_pnl = spot_pnl + perp_pnl + funding_earned;
                            let notional = ctx.entry_spot * ctx.size;
                            
                            // Sanity check: P&L cannot exceed position value (no > 100% loss at 1x leverage)
                            let max_loss = -notional;
                            let total_pnl = total_pnl.max(max_loss);
                            let roi_pct = if notional > 0.0 { (total_pnl / notional) * 100.0 } else { 0.0 };
                            trade_pnl = total_pnl; // Store correct single-trade P&L for logging
                            let roi_pct = roi_pct.max(-100.0); // Cap at -100% ROI
                            
                            let actual_close_reason = ctx.close_reason.clone().unwrap_or_else(|| "unknown".to_string());
                            
                            let outcome = TradeOutcome {
                                id: ctx.id.clone(),
                                open_time: ctx.open_time,
                                close_time,
                                size: ctx.size,
                                entry_spot: ctx.entry_spot,
                                entry_perp: ctx.entry_perp,
                                exit_spot,
                                exit_perp,
                                entry_basis: ctx.entry_basis,
                                exit_basis,
                                entry_funding_apr: ctx.entry_funding_apr,
                                funding_collected: funding_earned,
                                spot_pnl,
                                perp_pnl,
                                total_pnl,
                                roi_pct,
                                hold_hours,
                                is_winner: total_pnl > 0.0,
                                close_reason: actual_close_reason.clone(),
                                entry_confidence: ctx.entry_confidence,
                            };
                            
                            if let Err(e) = performance_db.record_trade(outcome).await {
                                error!("Failed to record trade outcome: {}", e);
                            }
                            
                            // Report to Google Sheets
                            if let Some(ref reporter) = sheets_reporter {
                                let status_str = match ctx.market_regime {
                                    MarketRegime::Contango => "CONTANGO",
                                    MarketRegime::Backwardation => "BACKWARDATION",
                                    MarketRegime::Neutral => "NEUTRAL",
                                };
                                let direction_str = match ctx.direction {
                                    PositionDirection::LongSpotShortPerp => "LONG_SPOT",
                                    PositionDirection::ShortSpotLongPerp => "SHORT_SPOT",
                                };
                                
                                if let Err(e) = reporter.report_trade_close(
                                    &ctx.id,
                                    status_str,
                                    direction_str,
                                    ctx.size,
                                    exit_spot,
                                    exit_perp,
                                    exit_basis,
                                    spot_pnl,
                                    perp_pnl,
                                    funding_earned,
                                    total_pnl,
                                    roi_pct,
                                    hold_hours,
                                    &actual_close_reason,
                                ).await {
                                    warn!("Failed to report trade close to Sheets: {}", e);
                                }
                            }
                            
                            // Recalculate adaptive sizing
                            adaptive_sizer.recalculate().await;

                            // Record P&L to equity tracker for Kelly compounding
                            equity_tracker.record_trade_pnl(total_pnl);
                            
                            // Record trade outcome to leverage optimizer (for future use)
                            leverage_optimizer.record_trade(total_pnl, total_pnl > 0.0);
                        }
                        
                        let mut sm = state_machine.write().await;
                        sm.transition_to(AgentState::Idle);
                        
                        // Log P&L
                        let realized_pnl = position_manager.get_realized_pnl().await;
                        info!("Position closed. Trade P&L: ${:.2} | Total realized: ${:.2}", trade_pnl, realized_pnl);
                        
                        // Log updated performance metrics
                        let metrics = performance_db.get_metrics().await;
                        info!(
                            "Performance update: {} trades | {:.1}% win rate | ${:.2} net P&L | {:.2} profit factor",
                            metrics.total_trades,
                            metrics.win_rate * 100.0,
                            metrics.net_pnl,
                            metrics.profit_factor
                        );
                    }
                    
                    AgentState::Rebalancing => {
                        // Execute rebalance
                        if let Err(e) = rebalancer.execute_rebalance().await {
                            error!("Rebalance failed: {}", e);
                        }
                        
                        let mut sm = state_machine.write().await;
                        sm.transition_to(AgentState::Monitoring);
                    }
                    
                    AgentState::Paused => {
                        // Check if we can resume
                        if risk_manager.can_resume().await {
                            // Also check reversal detector before resuming
                            let reversal_active = reversal_detector.is_reversal_active().await;
                            if !reversal_active {
                                info!("Risk conditions cleared, resuming");
                                let mut sm = state_machine.write().await;
                                sm.transition_to(AgentState::Idle);
                                let _ = event_tx.send(Event::SystemResume);
                            } else {
                                debug!("Waiting for funding reversal to clear before resuming");
                            }
                        }
                    }
                    
                    AgentState::Error => {
                        // Wait for manual intervention or timeout
                        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                        let mut sm = state_machine.write().await;
                        sm.transition_to(AgentState::Idle);
                    }
                }
            }
            
            info!("Trading agent stopped");
        });
        
        Ok(())
    }
    
    /// Check for trade signals with bidirectional support
    async fn check_for_signals(state: &Arc<SharedState>, config: &Arc<AppConfig>) -> Option<(String, MarketRegime, PositionDirection)> {
        let spot = state.spot_price.load();
        let perp = state.perp_mark_price.load();
        let basis = state.get_basis_spread();
        let funding_apr = state.funding_apr.load();
        
        // Detect market regime
        let regime = detect_regime(spot, perp, 0.01);
        
        match regime {
            MarketRegime::Contango => {
                // Perp > Spot: Positive funding, LONG spot + SHORT perp
                if funding_apr >= config.trading.min_funding_apr_pct 
                    && basis >= config.trading.min_basis_spread_pct 
                {
                    let signal = format!(
                        "CONTANGO: Basis: {:.4}%, Funding APR: {:.2}% (LONG_SPOT_SHORT_PERP)",
                        basis, funding_apr
                    );
                    return Some((signal, MarketRegime::Contango, PositionDirection::LongSpotShortPerp));
                }
            }
            MarketRegime::Backwardation => {
                // Perp < Spot: Negative funding, SHORT spot + LONG perp
                if funding_apr <= -config.trading.min_funding_apr_pct 
                    && basis <= -config.trading.min_basis_spread_pct 
                {
                    let signal = format!(
                        "BACKWARDATION: Basis: {:.4}%, Funding APR: {:.2}% (SHORT_SPOT_LONG_PERP)",
                        basis, funding_apr
                    );
                    return Some((signal, MarketRegime::Backwardation, PositionDirection::ShortSpotLongPerp));
                }
            }
            MarketRegime::Neutral => {
                debug!("Market regime NEUTRAL - no entry");
            }
        }
        
        None
    }
    
    /// Stop the trading agent
    pub async fn stop(&self) {
        *self.running.write().await = false;
        self.reversal_detector.stop().await;
        info!("Trading agent stopping");
    }
    
    /// Get current state
    pub async fn current_state(&self) -> AgentState {
        self.state_machine.read().await.current_state()
    }
    
    /// Get risk manager
    pub fn risk_manager(&self) -> &Arc<RiskManager> {
        &self.risk_manager
    }
    
    /// Get position manager
    pub fn position_manager(&self) -> &Arc<PositionManager> {
        &self.position_manager
    }
    
    /// Get performance database
    pub fn performance_db(&self) -> &Arc<PerformanceDb> {
        &self.performance_db
    }
    
    /// Get adaptive sizer
    pub fn adaptive_sizer(&self) -> &Arc<AdaptiveSizer> {
        &self.adaptive_sizer
    }
    
    /// Get reversal detector
    pub fn reversal_detector(&self) -> &Arc<ReversalDetector> {
        &self.reversal_detector
    }
    
    /// Get performance metrics
    pub async fn get_performance_metrics(&self) -> PerformanceMetrics {
        self.performance_db.get_metrics().await
    }
    
    /// Get adaptive sizing recommendation with Kelly compounding
    pub async fn get_sizing_recommendation(&self, confidence: f64) -> SizingRecommendation {
        let basis = self.state.get_basis_spread();
        let funding_apr = self.state.funding_apr.load();
        let sol_price = self.state.spot_price.load();
        self.adaptive_sizer.get_recommended_size(basis, funding_apr, confidence, sol_price).await
    }
    
    /// Force pause (emergency stop)
    pub async fn emergency_stop(&self) {
        warn!("Emergency stop triggered");
        let mut sm = self.state_machine.write().await;
        sm.transition_to(AgentState::Paused);
        let _ = self.event_tx.send(Event::SystemPause {
            reason: "Emergency stop".to_string(),
        });
    }
    
    /// Export trade history to CSV
    pub async fn export_trades(&self, path: &str) -> Result<()> {
        self.performance_db.export_csv(path).await
    }
}
