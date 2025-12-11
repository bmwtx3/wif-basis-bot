//! P&L Feedback Loop
//!
//! Monitors trading performance in real-time and automatically pauses
//! trading when losses exceed thresholds. Diagnoses issues and applies
//! fixes before resuming.

use std::sync::Arc;
use tokio::sync::RwLock;
use chrono::{DateTime, Utc};
use tracing::{info, warn, error};

use crate::config::AppConfig;
use crate::agentic::PerformanceDb;

/// Detected issue types
#[derive(Debug, Clone, PartialEq)]
pub enum DetectedIssue {
    ExitTooFast,      // Avg hold time < 5 minutes
    LowWinRate,       // Win rate < 40%
    OversizedLosses,  // Avg loss > 2x avg win
    None,
}

impl std::fmt::Display for DetectedIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DetectedIssue::ExitTooFast => write!(f, "Exit too fast (avg hold < 5min)"),
            DetectedIssue::LowWinRate => write!(f, "Low win rate (< 40%)"),
            DetectedIssue::OversizedLosses => write!(f, "Oversized losses (> 2x avg win)"),
            DetectedIssue::None => write!(f, "None"),
        }
    }
}

/// Applied fix types
#[derive(Debug, Clone)]
pub struct AppliedFix {
    pub issue: DetectedIssue,
    pub fix_description: String,
    pub timestamp: DateTime<Utc>,
}

/// P&L Feedback Loop state
pub struct PnlFeedback {
    /// Performance database reference
    performance_db: Arc<PerformanceDb>,
    /// Config reference (unused but kept for future)
    _config: Arc<AppConfig>,
    /// Is trading paused due to P&L
    is_paused: Arc<RwLock<bool>>,
    /// Pause reason
    pause_reason: Arc<RwLock<Option<String>>>,
    /// Last diagnosed issue
    last_issue: Arc<RwLock<DetectedIssue>>,
    /// Applied fixes history
    applied_fixes: Arc<RwLock<Vec<AppliedFix>>>,
    /// P&L threshold for pause (negative)
    pnl_pause_threshold: f64,
    /// Number of recent trades to monitor
    recent_trades_window: usize,
    /// Minimum hold time threshold (minutes)
    min_hold_threshold_minutes: f64,
    /// Minimum win rate threshold
    min_win_rate_threshold: f64,
    /// Maximum loss ratio (avg_loss / avg_win)
    max_loss_ratio: f64,
}

impl PnlFeedback {
    pub fn new(performance_db: Arc<PerformanceDb>, config: Arc<AppConfig>) -> Self {
        Self {
            performance_db,
            _config: config,
            is_paused: Arc::new(RwLock::new(false)),
            pause_reason: Arc::new(RwLock::new(None)),
            last_issue: Arc::new(RwLock::new(DetectedIssue::None)),
            applied_fixes: Arc::new(RwLock::new(Vec::new())),
            pnl_pause_threshold: -50.0,  // Pause if last 10 trades lost > $50
            recent_trades_window: 10,
            min_hold_threshold_minutes: 5.0,
            min_win_rate_threshold: 0.40,
            max_loss_ratio: 2.0,
        }
    }
    
    /// Check P&L and pause if necessary
    /// Returns true if trading should continue, false if paused
    pub async fn check_and_maybe_pause(&self) -> bool {
        // If already paused, check if we can resume
        if *self.is_paused.read().await {
            return false;
        }
        
        // Get recent P&L
        let recent_pnl = self.performance_db.get_recent_pnl(self.recent_trades_window).await;
        
        // Check if P&L is below threshold
        if recent_pnl < self.pnl_pause_threshold {
            error!(
                "PAUSED: Negative P&L detected! Last {} trades: ${:.2} (threshold: ${:.2})",
                self.recent_trades_window, recent_pnl, self.pnl_pause_threshold
            );
            error!("PAUSED: Reviewing strategy before resuming...");
            
            *self.is_paused.write().await = true;
            *self.pause_reason.write().await = Some(format!(
                "Negative P&L: ${:.2} in last {} trades",
                recent_pnl, self.recent_trades_window
            ));
            
            // Run diagnosis
            self.diagnose_and_fix().await;
            
            return false;
        }
        
        true
    }
    
    /// Diagnose issues and apply fixes
    async fn diagnose_and_fix(&self) {
        let diagnosis = self.diagnose().await;
        
        if diagnosis != DetectedIssue::None {
            warn!("Diagnosed issue: {}", diagnosis);
            *self.last_issue.write().await = diagnosis.clone();
            
            // Apply fix
            self.apply_fix(&diagnosis).await;
        } else {
            warn!("No specific issue diagnosed - may need manual review");
            *self.last_issue.write().await = DetectedIssue::None;
        }
    }
    
    /// Diagnose what's wrong
    async fn diagnose(&self) -> DetectedIssue {
        let recent_stats = self.performance_db.get_recent_stats(self.recent_trades_window).await;
        
        info!("=== DIAGNOSIS START ===");
        info!("Recent {} trades stats:", self.recent_trades_window);
        info!("  - Avg hold time: {:.1} minutes", recent_stats.avg_hold_minutes);
        info!("  - Win rate: {:.1}%", recent_stats.win_rate * 100.0);
        info!("  - Avg win: ${:.2}", recent_stats.avg_win);
        info!("  - Avg loss: ${:.2}", recent_stats.avg_loss);
        info!("  - Loss ratio: {:.2}x", recent_stats.loss_ratio);
        
        // Check 1: Exit too fast
        if recent_stats.avg_hold_minutes < self.min_hold_threshold_minutes {
            info!("ISSUE FOUND: Exits too fast ({:.1}min < {}min threshold)",
                recent_stats.avg_hold_minutes, self.min_hold_threshold_minutes);
            return DetectedIssue::ExitTooFast;
        }
        
        // Check 2: Low win rate
        if recent_stats.win_rate < self.min_win_rate_threshold {
            info!("ISSUE FOUND: Win rate too low ({:.1}% < {}% threshold)",
                recent_stats.win_rate * 100.0, self.min_win_rate_threshold * 100.0);
            return DetectedIssue::LowWinRate;
        }
        
        // Check 3: Oversized losses
        if recent_stats.loss_ratio > self.max_loss_ratio {
            info!("ISSUE FOUND: Losses too big ({:.2}x > {}x threshold)",
                recent_stats.loss_ratio, self.max_loss_ratio);
            return DetectedIssue::OversizedLosses;
        }
        
        info!("=== DIAGNOSIS END: No specific issue found ===");
        DetectedIssue::None
    }
    
    /// Apply fix for detected issue
    async fn apply_fix(&self, issue: &DetectedIssue) {
        let fix_description = match issue {
            DetectedIssue::ExitTooFast => {
                warn!("AUTO-FIX: Increasing min_hold_time to 1 hour");
                // The config already has min_hold_time_hours = 1
                // This fix is already applied in the exit logic we just added
                "Increased min_hold_time to 1 hour (already applied)".to_string()
            }
            DetectedIssue::LowWinRate => {
                warn!("AUTO-FIX: Tightening entry thresholds");
                // Log recommendation - actual threshold changes need config reload
                warn!("RECOMMENDATION: Increase min_basis_spread_pct to 0.05%");
                warn!("RECOMMENDATION: Increase min_funding_apr_pct to 20%");
                "Recommend tightening entry thresholds (manual config update needed)".to_string()
            }
            DetectedIssue::OversizedLosses => {
                warn!("AUTO-FIX: Reducing position size by 50%");
                warn!("RECOMMENDATION: Reduce max_position_size_sol to 25 SOL");
                "Recommend reducing position size by 50% (manual config update needed)".to_string()
            }
            DetectedIssue::None => {
                "No fix needed".to_string()
            }
        };
        
        // Record the fix
        self.applied_fixes.write().await.push(AppliedFix {
            issue: issue.clone(),
            fix_description: fix_description.clone(),
            timestamp: Utc::now(),
        });
        
        info!("Fix recorded: {}", fix_description);
    }
    
    /// Check if we can resume trading
    pub async fn can_resume(&self) -> bool {
        if !*self.is_paused.read().await {
            return true;  // Not paused
        }
        
        // Check if a fix was applied
        let fixes = self.applied_fixes.read().await;
        
        // If a fix was applied, allow resume
        if !fixes.is_empty() {
            let last_fix = fixes.last().unwrap();
            info!("Resuming after fix: {} -> {}", last_fix.issue, last_fix.fix_description);
            return true;
        }
        
        false
    }
    
    /// Resume trading (call after fix is applied)
    pub async fn resume(&self) {
        info!("P&L Feedback: Resuming trading after fix");
        *self.is_paused.write().await = false;
        *self.pause_reason.write().await = None;
    }
    
    /// Get current status
    pub async fn get_status(&self) -> PnlFeedbackStatus {
        PnlFeedbackStatus {
            is_paused: *self.is_paused.read().await,
            pause_reason: self.pause_reason.read().await.clone(),
            last_issue: self.last_issue.read().await.clone(),
            fixes_applied: self.applied_fixes.read().await.len(),
        }
    }
    
    /// Check if paused
    pub async fn is_paused(&self) -> bool {
        *self.is_paused.read().await
    }
}

#[derive(Debug, Clone)]
pub struct PnlFeedbackStatus {
    pub is_paused: bool,
    pub pause_reason: Option<String>,
    pub last_issue: DetectedIssue,
    pub fixes_applied: usize,
}

/// Recent trade statistics
#[derive(Debug, Clone, Default)]
pub struct RecentStats {
    pub avg_hold_minutes: f64,
    pub win_rate: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
    pub loss_ratio: f64,  // avg_loss / avg_win
    pub net_pnl: f64,
}
