//! Readiness Checker
//!
//! Monitors trading metrics and sends email alert when bot is ready for live trading.
//! - Checks 10 criteria daily at 7:05 AM CST
//! - Sends ONE readiness alert when all criteria first pass
//! - Sends weekly progress updates on Mondays at 7:10 AM CST

use anyhow::Result;
use chrono::{Datelike, Timelike, Weekday};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tracing::{info, warn, error};

/// Time to check readiness: 7:05 AM CST
const READINESS_CHECK_HOUR_CST: u32 = 7;
const READINESS_CHECK_MINUTE_CST: u32 = 20;

/// Time for weekly progress: 7:10 AM CST on Mondays
const PROGRESS_UPDATE_HOUR_CST: u32 = 7;
const PROGRESS_UPDATE_MINUTE_CST: u32 = 25;

/// Readiness criteria thresholds
pub const MIN_TRADES: u32 = 50;
pub const MIN_WIN_RATE: f64 = 0.55;
pub const MIN_PROFIT_FACTOR: f64 = 1.5;
pub const MIN_SHARPE_RATIO: f64 = 1.0;
pub const MAX_DRAWDOWN_PCT: f64 = 10.0;
pub const MIN_OPTIMIZER_RUNS: u32 = 2;
pub const MIN_UPTIME_DAYS: f64 = 7.0;

/// Persisted readiness state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadinessState {
    pub readiness_email_sent: bool,
    pub last_progress_email: Option<String>,
    pub first_ready_date: Option<String>,
    pub contango_trades: u32,
    pub backwardation_trades: u32,
    pub last_check_date: Option<String>,
    pub optimizer_runs: u32,
    pub bot_start_time: Option<i64>,
    pub last_critical_error: Option<i64>,
}

impl Default for ReadinessState {
    fn default() -> Self {
        Self {
            readiness_email_sent: false,
            last_progress_email: None,
            first_ready_date: None,
            contango_trades: 0,
            backwardation_trades: 0,
            last_check_date: None,
            optimizer_runs: 0,
            bot_start_time: Some(chrono::Utc::now().timestamp_millis()),
            last_critical_error: None,
        }
    }
}

/// Individual criterion result
#[derive(Debug, Clone)]
pub struct CriterionResult {
    pub name: String,
    pub passed: bool,
    pub current_value: String,
    pub required_value: String,
}

/// Full readiness assessment
#[derive(Debug, Clone)]
pub struct ReadinessAssessment {
    pub all_passed: bool,
    pub passed_count: u32,
    pub total_count: u32,
    pub criteria: Vec<CriterionResult>,
    pub estimated_days_to_ready: Option<f64>,
}

/// Readiness checker
pub struct ReadinessChecker {
    state_path: String,
    state: ReadinessState,
}

impl ReadinessChecker {
    /// Create new checker, loading state from file
    pub async fn new(data_dir: &str) -> Self {
        let state_path = format!("{}/readiness_state.json", data_dir);
        let state = Self::load_state(&state_path).await.unwrap_or_default();
        
        Self { state_path, state }
    }
    
    /// Load state from file
    async fn load_state(path: &str) -> Result<ReadinessState> {
        if Path::new(path).exists() {
            let content = tokio::fs::read_to_string(path).await?;
            let state: ReadinessState = serde_json::from_str(&content)?;
            Ok(state)
        } else {
            Ok(ReadinessState::default())
        }
    }
    
    /// Save state to file
    pub async fn save_state(&self) -> Result<()> {
        let json = serde_json::to_string_pretty(&self.state)?;
        tokio::fs::write(&self.state_path, json).await?;
        Ok(())
    }
    
    /// Get current time in CST
    fn now_cst() -> chrono::DateTime<chrono_tz::Tz> {
        chrono::Utc::now().with_timezone(&chrono_tz::US::Central)
    }
    
    /// Check if it's time for daily readiness check (7:05 AM CST)
    pub async fn is_readiness_check_time(&self) -> bool {
        let now_cst = Self::now_cst();
        let today = now_cst.format("%Y-%m-%d").to_string();
        
        // Check if already checked today
        if let Some(ref last) = self.state.last_check_date {
            if last == &today {
                return false;
            }
        }
        
        let current_hour = now_cst.hour();
        let current_minute = now_cst.minute();
        
        if current_hour > READINESS_CHECK_HOUR_CST {
            return true;
        }
        if current_hour == READINESS_CHECK_HOUR_CST && current_minute >= READINESS_CHECK_MINUTE_CST {
            return true;
        }
        
        false
    }
    
    /// Check if it's time for weekly progress update (Monday 7:10 AM CST)
    pub async fn is_progress_update_time(&self) -> bool {
        let now_cst = Self::now_cst();
        
        // Must be Monday
        if now_cst.weekday() != Weekday::Mon {
            return false;
        }
        
        let today = now_cst.format("%Y-%m-%d").to_string();
        
        // Check if already sent this week
        if let Some(ref last) = self.state.last_progress_email {
            if last.starts_with(&today) {
                return false;
            }
        }
        
        let current_hour = now_cst.hour();
        let current_minute = now_cst.minute();
        
        if current_hour > PROGRESS_UPDATE_HOUR_CST {
            return true;
        }
        if current_hour == PROGRESS_UPDATE_HOUR_CST && current_minute >= PROGRESS_UPDATE_MINUTE_CST {
            return true;
        }
        
        false
    }
    
    /// Record a trade (call when trade closes)
    pub fn record_trade(&mut self, is_contango: bool) {
        if is_contango {
            self.state.contango_trades += 1;
        } else {
            self.state.backwardation_trades += 1;
        }
    }
    
    /// Record optimizer run
    pub fn record_optimizer_run(&mut self) {
        self.state.optimizer_runs += 1;
    }
    
    /// Record critical error
    pub fn record_critical_error(&mut self) {
        self.state.last_critical_error = Some(chrono::Utc::now().timestamp_millis());
    }
    
    /// Check if readiness email was already sent
    pub fn was_readiness_email_sent(&self) -> bool {
        self.state.readiness_email_sent
    }
    
    /// Mark readiness email as sent
    pub async fn mark_readiness_email_sent(&mut self) {
        self.state.readiness_email_sent = true;
        self.state.first_ready_date = Some(chrono::Utc::now().format("%Y-%m-%d").to_string());
        let _ = self.save_state().await;
    }
    
    /// Mark check completed for today
    pub async fn mark_check_completed(&mut self) {
        self.state.last_check_date = Some(Self::now_cst().format("%Y-%m-%d").to_string());
        let _ = self.save_state().await;
    }
    
    /// Mark progress email sent
    pub async fn mark_progress_email_sent(&mut self) {
        self.state.last_progress_email = Some(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
        let _ = self.save_state().await;
    }
    
    /// Reset readiness flag (if criteria fail after being ready)
    pub async fn reset_readiness_flag(&mut self) {
        if self.state.readiness_email_sent {
            self.state.readiness_email_sent = false;
            self.state.first_ready_date = None;
            let _ = self.save_state().await;
            warn!("Readiness flag reset - criteria no longer met");
        }
    }
    
    /// Assess readiness against all criteria
    pub fn assess_readiness(
        &self,
        total_trades: u32,
        win_rate: f64,
        profit_factor: f64,
        sharpe_ratio: f64,
        max_drawdown_pct: f64,
        uptime_hours: f64,
        pnl_consistent: bool,
    ) -> ReadinessAssessment {
        let mut criteria = Vec::new();
        
        // 1. Total trades >= 50
        criteria.push(CriterionResult {
            name: "Total Trades".to_string(),
            passed: total_trades >= MIN_TRADES,
            current_value: format!("{}", total_trades),
            required_value: format!("{}+", MIN_TRADES),
        });
        
        // 2. Win rate >= 55%
        criteria.push(CriterionResult {
            name: "Win Rate".to_string(),
            passed: win_rate >= MIN_WIN_RATE,
            current_value: format!("{:.1}%", win_rate * 100.0),
            required_value: format!("{:.0}%+", MIN_WIN_RATE * 100.0),
        });
        
        // 3. Profit factor >= 1.5
        criteria.push(CriterionResult {
            name: "Profit Factor".to_string(),
            passed: profit_factor >= MIN_PROFIT_FACTOR,
            current_value: format!("{:.2}", profit_factor),
            required_value: format!("{:.1}+", MIN_PROFIT_FACTOR),
        });
        
        // 4. Sharpe ratio >= 1.0
        criteria.push(CriterionResult {
            name: "Sharpe Ratio".to_string(),
            passed: sharpe_ratio >= MIN_SHARPE_RATIO,
            current_value: format!("{:.2}", sharpe_ratio),
            required_value: format!("{:.1}+", MIN_SHARPE_RATIO),
        });
        
        // 5. Max drawdown <= 10%
        criteria.push(CriterionResult {
            name: "Max Drawdown".to_string(),
            passed: max_drawdown_pct <= MAX_DRAWDOWN_PCT,
            current_value: format!("{:.1}%", max_drawdown_pct),
            required_value: format!("<{:.0}%", MAX_DRAWDOWN_PCT),
        });
        
        // 6. SelfOptimizer runs >= 2
        criteria.push(CriterionResult {
            name: "Optimizer Runs".to_string(),
            passed: self.state.optimizer_runs >= MIN_OPTIMIZER_RUNS,
            current_value: format!("{}", self.state.optimizer_runs),
            required_value: format!("{}+", MIN_OPTIMIZER_RUNS),
        });
        
        // 7. Uptime >= 7 days
        let uptime_days = uptime_hours / 24.0;
        criteria.push(CriterionResult {
            name: "Bot Uptime".to_string(),
            passed: uptime_days >= MIN_UPTIME_DAYS,
            current_value: format!("{:.1} days", uptime_days),
            required_value: format!("{:.0}+ days", MIN_UPTIME_DAYS),
        });
        
        // 8. Has contango trades
        criteria.push(CriterionResult {
            name: "Contango Trades".to_string(),
            passed: self.state.contango_trades > 0,
            current_value: format!("{}", self.state.contango_trades),
            required_value: "1+".to_string(),
        });
        
        // 9. Has backwardation trades
        criteria.push(CriterionResult {
            name: "Backwardation Trades".to_string(),
            passed: self.state.backwardation_trades > 0,
            current_value: format!("{}", self.state.backwardation_trades),
            required_value: "1+".to_string(),
        });
        
        // 10. No critical errors in 7 days
        let seven_days_ago = chrono::Utc::now().timestamp_millis() - (7 * 24 * 60 * 60 * 1000);
        let no_recent_errors = self.state.last_critical_error
            .map(|t| t < seven_days_ago)
            .unwrap_or(true);
        criteria.push(CriterionResult {
            name: "Critical Errors (7d)".to_string(),
            passed: no_recent_errors,
            current_value: if no_recent_errors { "0".to_string() } else { "Yes".to_string() },
            required_value: "0".to_string(),
        });
        
        // 11. P&L consistency
        criteria.push(CriterionResult {
            name: "P&L Consistency".to_string(),
            passed: pnl_consistent,
            current_value: if pnl_consistent { "Consistent".to_string() } else { "Mismatch".to_string() },
            required_value: "Consistent".to_string(),
        });
        
        let passed_count = criteria.iter().filter(|c| c.passed).count() as u32;
        let total_count = criteria.len() as u32;
        let all_passed = passed_count == total_count;
        
        // Estimate days to ready based on trade frequency
        let estimated_days = if total_trades > 0 && total_trades < MIN_TRADES {
            let trades_needed = MIN_TRADES - total_trades;
            let days_since_start = uptime_days.max(1.0);
            let trades_per_day = total_trades as f64 / days_since_start;
            if trades_per_day > 0.0 {
                Some(trades_needed as f64 / trades_per_day)
            } else {
                None
            }
        } else {
            None
        };
        
        ReadinessAssessment {
            all_passed,
            passed_count,
            total_count,
            criteria,
            estimated_days_to_ready: estimated_days,
        }
    }
    
    /// Format readiness email HTML
    pub fn format_readiness_email(&self, assessment: &ReadinessAssessment) -> String {
        let criteria_rows: String = assessment.criteria.iter()
            .map(|c| {
                let icon = if c.passed { "✅" } else { "❌" };
                let color = if c.passed { "#28a745" } else { "#dc3545" };
                format!(
                    "<tr><td>{}</td><td style=\"color: {};\">{} {}</td><td>{}</td></tr>",
                    c.name, color, icon, c.current_value, c.required_value
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        
        format!(r#"
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 600px; margin: 0 auto; padding: 20px; background: #f5f5f5; }}
        .card {{ background: white; border-radius: 8px; padding: 24px; margin-bottom: 16px; box-shadow: 0 2px 4px rgba(0,0,0,0.1); }}
        .header {{ font-size: 24px; font-weight: bold; margin-bottom: 8px; color: #28a745; }}
        .success-banner {{ background: #d4edda; border: 2px solid #28a745; border-radius: 8px; padding: 16px; margin: 16px 0; text-align: center; }}
        table {{ width: 100%; border-collapse: collapse; margin: 12px 0; }}
        th, td {{ padding: 8px; text-align: left; border-bottom: 1px solid #eee; }}
        th {{ background: #f8f9fa; }}
        .section {{ margin-top: 20px; padding-top: 16px; border-top: 1px solid #eee; }}
        .section-title {{ font-weight: bold; margin-bottom: 12px; }}
        .next-steps {{ background: #e7f3ff; border: 1px solid #0066cc; border-radius: 8px; padding: 16px; margin: 16px 0; }}
        .warning {{ background: #fff3cd; border: 1px solid #ffc107; border-radius: 8px; padding: 12px; margin: 16px 0; }}
    </style>
</head>
<body>
    <div class="card">
        <div class="header">🚀 READY FOR LIVE TRADING</div>
        
        <div class="success-banner">
            <strong style="font-size: 18px;">✅ ALL CRITERIA PASSED</strong>
            <p style="margin: 8px 0 0 0;">Bot is ready for live trading consideration</p>
        </div>
        
        <div class="section">
            <div class="section-title">📊 Readiness Metrics</div>
            <table>
                <tr><th>Criterion</th><th>Status</th><th>Required</th></tr>
                {}
            </table>
        </div>
        
        <div class="next-steps">
            <div class="section-title">📋 Recommended Next Steps</div>
            <ol style="margin: 0; padding-left: 20px;">
                <li>Review dashboard at <a href="http://178.156.180.233:8081">http://178.156.180.233:8081</a></li>
                <li>Start with 10-25% of intended capital</li>
                <li>Monitor closely for first week</li>
                <li>Scale up gradually if profitable</li>
            </ol>
        </div>
        
        <div class="warning">
            <strong>⚠️ Important:</strong> This is an automated alert. The bot will NOT auto-switch to live trading. Manual action is required to enable live trading.
        </div>
    </div>
    
    <p style="text-align: center; color: #999; font-size: 12px;">
        WIF Basis Trading Bot • Readiness Alert
    </p>
</body>
</html>
        "#, criteria_rows)
    }
    
    /// Format weekly progress email HTML
    pub fn format_progress_email(&self, assessment: &ReadinessAssessment) -> String {
        let criteria_rows: String = assessment.criteria.iter()
            .map(|c| {
                let icon = if c.passed { "✅" } else { "⏳" };
                let color = if c.passed { "#28a745" } else { "#6c757d" };
                format!(
                    "<tr><td>{}</td><td style=\"color: {};\">{} {}</td><td>{}</td></tr>",
                    c.name, color, icon, c.current_value, c.required_value
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        
        let estimate_html = if let Some(days) = assessment.estimated_days_to_ready {
            format!(
                "<p><strong>Estimated time to readiness:</strong> ~{:.0} days (based on current trade frequency)</p>",
                days
            )
        } else {
            String::new()
        };
        
        let progress_pct = (assessment.passed_count as f64 / assessment.total_count as f64) * 100.0;
        
        format!(r#"
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 600px; margin: 0 auto; padding: 20px; background: #f5f5f5; }}
        .card {{ background: white; border-radius: 8px; padding: 24px; margin-bottom: 16px; box-shadow: 0 2px 4px rgba(0,0,0,0.1); }}
        .header {{ font-size: 24px; font-weight: bold; margin-bottom: 8px; }}
        .progress-bar {{ background: #e9ecef; border-radius: 4px; height: 24px; margin: 16px 0; overflow: hidden; }}
        .progress-fill {{ background: linear-gradient(90deg, #28a745, #20c997); height: 100%; border-radius: 4px; display: flex; align-items: center; justify-content: center; color: white; font-weight: bold; }}
        table {{ width: 100%; border-collapse: collapse; margin: 12px 0; }}
        th, td {{ padding: 8px; text-align: left; border-bottom: 1px solid #eee; }}
        th {{ background: #f8f9fa; }}
        .section {{ margin-top: 20px; padding-top: 16px; border-top: 1px solid #eee; }}
        .section-title {{ font-weight: bold; margin-bottom: 12px; }}
    </style>
</head>
<body>
    <div class="card">
        <div class="header">📈 Weekly Progress Update</div>
        <p style="color: #666;">{}</p>
        
        <div class="progress-bar">
            <div class="progress-fill" style="width: {:.0}%;">{}/{} Criteria</div>
        </div>
        
        {}
        
        <div class="section">
            <div class="section-title">📊 Criteria Status</div>
            <table>
                <tr><th>Criterion</th><th>Status</th><th>Required</th></tr>
                {}
            </table>
        </div>
        
        <div class="section">
            <p style="color: #666;">
                ✅ = Passed | ⏳ = In Progress<br>
                All criteria must pass before live trading is recommended.
            </p>
        </div>
    </div>
    
    <p style="text-align: center; color: #999; font-size: 12px;">
        WIF Basis Trading Bot • Weekly Progress Report
    </p>
</body>
</html>
        "#,
            chrono::Utc::now().format("%Y-%m-%d"),
            progress_pct,
            assessment.passed_count, assessment.total_count,
            estimate_html,
            criteria_rows
        )
    }
    
    /// Get state reference for inspection
    pub fn state(&self) -> &ReadinessState {
        &self.state
    }
    
    /// Get mutable state reference
    pub fn state_mut(&mut self) -> &mut ReadinessState {
        &mut self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_default_state() {
        let state = ReadinessState::default();
        assert!(!state.readiness_email_sent);
        assert_eq!(state.contango_trades, 0);
        assert_eq!(state.backwardation_trades, 0);
    }
}
