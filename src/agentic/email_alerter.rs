//! Email Alerter
//!
//! Sends email alerts for:
//! - Daily summary (once per day at 8:45 PM CST)
//! - Daily health check (once per day at 7:00 AM CST)
//! - Critical alerts (immediate)
//!
//! Uses SendGrid API

use anyhow::Result;
use chrono::Timelike;
use reqwest::Client;
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{error, info};

/// Daily summary send time: 8:45 PM CST (20:45)
const DAILY_SUMMARY_HOUR_CST: u32 = 21;
const DAILY_SUMMARY_MINUTE_CST: u32 = 0;

/// Daily health check time: 7:00 AM CST (07:00)
const HEALTH_CHECK_HOUR_CST: u32 = 7;
const HEALTH_CHECK_MINUTE_CST: u32 = 15;

/// Email alerter using SendGrid
pub struct EmailAlerter {
    /// HTTP client
    client: Client,
    /// SendGrid API key
    api_key: String,
    /// Recipient email
    to_email: String,
    /// Sender email (must be verified in SendGrid)
    from_email: String,
    /// Is enabled
    enabled: bool,
    /// Last daily summary date (YYYY-MM-DD in CST)
    last_summary_date: Arc<RwLock<Option<String>>>,
    /// Last health check date (YYYY-MM-DD in CST)
    last_health_check_date: Arc<RwLock<Option<String>>>,
}

/// Daily summary data
#[derive(Debug, Clone)]
pub struct DailySummary {
    pub date: String,
    pub trades_today: u32,
    pub wins: u32,
    pub losses: u32,
    pub net_pnl_today: f64,
    pub total_trades: u32,
    pub total_pnl: f64,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub current_position: Option<PositionSummary>,
    pub current_funding_apr: f64,
    pub current_basis: f64,
    pub bot_status: String,
    pub uptime_hours: f64,
}

#[derive(Debug, Clone)]
pub struct PositionSummary {
    pub size_sol: f64,
    pub entry_price: f64,
    pub unrealized_pnl: f64,
    pub hold_hours: f64,
}

/// Critical alert data
#[derive(Debug, Clone)]
pub struct CriticalAlert {
    pub alert_type: String,
    pub message: String,
    pub value: Option<f64>,
    pub threshold: Option<f64>,
    pub recommended_action: String,
}

/// Daily health check report
#[derive(Debug, Clone)]
pub struct HealthCheckReport {
    pub date: String,
    pub bot_status: String,
    pub uptime_hours: f64,
    pub memory_mb: f64,
    pub position: Option<PositionSummary>,
    pub trades_24h: TradeSummary24h,
    pub cumulative_stats: CumulativeStats,
    pub agentic_status: AgenticStatus,
    pub data_feed_status: DataFeedStatus,
    pub warnings: Vec<String>,
    pub errors_24h: Vec<String>,
    pub action_required: bool,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TradeSummary24h {
    pub opened: u32,
    pub closed: u32,
    pub net_pnl: f64,
}

#[derive(Debug, Clone)]
pub struct CumulativeStats {
    pub total_trades: u32,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub total_realized_pnl: f64,
    pub current_equity: f64,
}

#[derive(Debug, Clone)]
pub struct AgenticStatus {
    pub self_optimizer_trades: u32,
    pub self_optimizer_threshold: u32,
    pub health_status: String,
    pub adaptive_multiplier: f64,
}

#[derive(Debug, Clone)]
pub struct DataFeedStatus {
    pub pyth: FeedStatus,
    pub drift: FeedStatus,
    pub jupiter: FeedStatus,
}

#[derive(Debug, Clone)]
pub struct FeedStatus {
    pub status: String,  // PASS, WARNING, FAIL
    pub last_price: f64,
    pub last_update_secs: u64,
}

/// SendGrid email request
#[derive(Serialize)]
struct SendGridRequest {
    personalizations: Vec<Personalization>,
    from: EmailAddress,
    subject: String,
    content: Vec<Content>,
}

#[derive(Serialize)]
struct Personalization {
    to: Vec<EmailAddress>,
}

#[derive(Serialize)]
struct EmailAddress {
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Serialize)]
struct Content {
    #[serde(rename = "type")]
    content_type: String,
    value: String,
}

impl EmailAlerter {
    /// Create from environment variables
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("SENDGRID_API_KEY").ok()?;
        let to_email = std::env::var("ALERT_EMAIL").ok()?;
        let from_email = std::env::var("FROM_EMAIL")
            .unwrap_or_else(|_| to_email.clone());
        
        info!("Email alerter enabled → {} (summary 8:45PM, health 7:00AM CST)", to_email);
        
        Some(Self {
            client: Client::new(),
            api_key,
            to_email,
            from_email,
            enabled: true,
            last_summary_date: Arc::new(RwLock::new(None)),
            last_health_check_date: Arc::new(RwLock::new(None)),
        })
    }
    
    /// Create with explicit credentials
    pub fn new(api_key: &str, to_email: &str, from_email: &str) -> Self {
        Self {
            client: Client::new(),
            api_key: api_key.to_string(),
            to_email: to_email.to_string(),
            from_email: from_email.to_string(),
            enabled: true,
            last_summary_date: Arc::new(RwLock::new(None)),
            last_health_check_date: Arc::new(RwLock::new(None)),
        }
    }
    
    /// Check if alerter is enabled
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    
    /// Get current time in CST
    fn now_cst() -> chrono::DateTime<chrono_tz::Tz> {
        chrono::Utc::now().with_timezone(&chrono_tz::US::Central)
    }
    
    /// Check if it's time to send daily summary (8:45 PM CST)
    pub async fn is_daily_summary_time(&self) -> bool {
        let now_cst = Self::now_cst();
        let today = now_cst.format("%Y-%m-%d").to_string();
        
        let last_date = self.last_summary_date.read().await;
        if let Some(ref last) = *last_date {
            if last == &today {
                return false;
            }
        }
        drop(last_date);
        
        let current_hour = now_cst.hour();
        let current_minute = now_cst.minute();
        
        if current_hour > DAILY_SUMMARY_HOUR_CST {
            return true;
        }
        if current_hour == DAILY_SUMMARY_HOUR_CST && current_minute >= DAILY_SUMMARY_MINUTE_CST {
            return true;
        }
        
        false
    }
    
    /// Check if it's time to send health check (7:00 AM CST)
    pub async fn is_health_check_time(&self) -> bool {
        let now_cst = Self::now_cst();
        let today = now_cst.format("%Y-%m-%d").to_string();
        
        let last_date = self.last_health_check_date.read().await;
        if let Some(ref last) = *last_date {
            if last == &today {
                return false;
            }
        }
        drop(last_date);
        
        let current_hour = now_cst.hour();
        let current_minute = now_cst.minute();
        
        if current_hour > HEALTH_CHECK_HOUR_CST {
            return true;
        }
        if current_hour == HEALTH_CHECK_HOUR_CST && current_minute >= HEALTH_CHECK_MINUTE_CST {
            return true;
        }
        
        false
    }
    
    /// Send daily summary email
    pub async fn send_daily_summary(&self, summary: &DailySummary) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        
        let pnl_emoji = if summary.net_pnl_today >= 0.0 { "✅" } else { "❌" };
        let subject = format!(
            "📊 WIF Bot Daily Summary - {} | P&L: ${:.2} {}",
            summary.date,
            summary.net_pnl_today,
            pnl_emoji
        );
        
        let body = self.format_daily_summary(summary);
        
        self.send_email(&subject, &body).await?;
        
        let today = Self::now_cst().format("%Y-%m-%d").to_string();
        *self.last_summary_date.write().await = Some(today);
        
        info!("Daily summary email sent to {}", self.to_email);
        Ok(())
    }
    
    /// Send daily health check email
    pub async fn send_health_check(&self, report: &HealthCheckReport) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        
        let status_emoji = if report.action_required { "⚠️" } else { "✅" };
        let subject = format!(
            "{} WIF Bot Daily Health Check - {}",
            status_emoji,
            report.date
        );
        
        let body = self.format_health_check(report);
        
        self.send_email(&subject, &body).await?;
        
        let today = Self::now_cst().format("%Y-%m-%d").to_string();
        *self.last_health_check_date.write().await = Some(today);
        
        info!("Daily health check email sent to {}", self.to_email);
        Ok(())
    }
    
    /// Send critical alert email (immediate, no scheduling)
    pub async fn send_critical_alert(&self, alert: &CriticalAlert) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        
        let subject = format!("🚨 CRITICAL: {} - WIF Basis Bot", alert.alert_type);
        let body = self.format_critical_alert(alert);
        
        self.send_email(&subject, &body).await?;
        
        info!("Critical alert email sent: {}", alert.alert_type);
        Ok(())
    }
    
    /// Send email via SendGrid API
    async fn send_email(&self, subject: &str, html_body: &str) -> Result<()> {
        let request = SendGridRequest {
            personalizations: vec![Personalization {
                to: vec![EmailAddress {
                    email: self.to_email.clone(),
                    name: None,
                }],
            }],
            from: EmailAddress {
                email: self.from_email.clone(),
                name: Some("WIF Basis Bot".to_string()),
            },
            subject: subject.to_string(),
            content: vec![Content {
                content_type: "text/html".to_string(),
                value: html_body.to_string(),
            }],
        };
        
        let response = self.client
            .post("https://api.sendgrid.com/v3/mail/send")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await?;
        
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            error!("SendGrid error {}: {}", status, body);
            return Err(anyhow::anyhow!("SendGrid error {}: {}", status, body));
        }
        
        Ok(())
    }
    
    /// Format daily summary as HTML
    fn format_daily_summary(&self, s: &DailySummary) -> String {
        let pnl_color = if s.net_pnl_today >= 0.0 { "#28a745" } else { "#dc3545" };
        let total_pnl_color = if s.total_pnl >= 0.0 { "#28a745" } else { "#dc3545" };
        
        let position_html = if let Some(pos) = &s.current_position {
            let pos_color = if pos.unrealized_pnl >= 0.0 { "#28a745" } else { "#dc3545" };
            format!(
                r#"<p><strong>Position:</strong> {:.2} SOL @ ${:.2}<br>
                <span style="color: {};">Unrealized P&L: ${:.2}</span><br>
                Hold time: {:.1} hours</p>"#,
                pos.size_sol, pos.entry_price, pos_color, pos.unrealized_pnl, pos.hold_hours
            )
        } else {
            "<p><strong>Position:</strong> None</p>".to_string()
        };
        
        format!(r#"
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 600px; margin: 0 auto; padding: 20px; background: #f5f5f5; }}
        .card {{ background: white; border-radius: 8px; padding: 24px; margin-bottom: 16px; box-shadow: 0 2px 4px rgba(0,0,0,0.1); }}
        .header {{ font-size: 24px; font-weight: bold; margin-bottom: 8px; }}
        .stat {{ display: inline-block; margin-right: 24px; margin-bottom: 12px; }}
        .stat-value {{ font-size: 28px; font-weight: bold; }}
        .stat-label {{ font-size: 12px; color: #666; }}
        .section {{ margin-top: 20px; padding-top: 16px; border-top: 1px solid #eee; }}
    </style>
</head>
<body>
    <div class="card">
        <div class="header">📊 Daily Summary</div>
        <p style="color: #666;">{}</p>
        
        <div style="margin: 24px 0;">
            <div class="stat">
                <div class="stat-value" style="color: {};">${:.2}</div>
                <div class="stat-label">Today's P&L</div>
            </div>
            <div class="stat">
                <div class="stat-value">{}</div>
                <div class="stat-label">Trades</div>
            </div>
            <div class="stat">
                <div class="stat-value" style="color: #28a745;">{}</div>
                <div class="stat-label">Wins</div>
            </div>
            <div class="stat">
                <div class="stat-value" style="color: #dc3545;">{}</div>
                <div class="stat-label">Losses</div>
            </div>
        </div>
        
        <div class="section">
            <strong>All-Time Stats</strong>
            <p>Total Trades: {} | Win Rate: {:.1}% | Profit Factor: {:.2}</p>
            <p style="color: {};">Total P&L: ${:.2}</p>
        </div>
        
        <div class="section">
            <strong>Current Status</strong>
            <p>Bot: {} | Uptime: {:.1} hours</p>
            {}
            <p>Funding APR: {:.2}% | Basis: {:.3}%</p>
        </div>
    </div>
    
    <p style="text-align: center; color: #999; font-size: 12px;">
        WIF Basis Trading Bot • Daily summary sent at 8:45 PM CST
    </p>
</body>
</html>
        "#,
            s.date,
            pnl_color, s.net_pnl_today,
            s.trades_today,
            s.wins,
            s.losses,
            s.total_trades, s.win_rate * 100.0, s.profit_factor,
            total_pnl_color, s.total_pnl,
            s.bot_status, s.uptime_hours,
            position_html,
            s.current_funding_apr, s.current_basis
        )
    }
    
    /// Format health check as HTML
    fn format_health_check(&self, r: &HealthCheckReport) -> String {
        let status_color = if r.action_required { "#dc3545" } else { "#28a745" };
        let status_text = if r.action_required { "Review Recommended" } else { "All Systems Normal" };
        
        let position_html = if let Some(pos) = &r.position {
            let pos_color = if pos.unrealized_pnl >= 0.0 { "#28a745" } else { "#dc3545" };
            format!(
                r#"<tr><td>Current Position</td><td>{:.2} SOL @ ${:.2}</td></tr>
                <tr><td>Unrealized P&L</td><td style="color: {};">${:.2}</td></tr>
                <tr><td>Hold Time</td><td>{:.1} hours</td></tr>"#,
                pos.size_sol, pos.entry_price, pos_color, pos.unrealized_pnl, pos.hold_hours
            )
        } else {
            "<tr><td>Current Position</td><td>None (Idle)</td></tr>".to_string()
        };
        
        let feed_status_html = |name: &str, feed: &FeedStatus| -> String {
            let (color, icon) = match feed.status.as_str() {
                "PASS" => ("#28a745", "✅"),
                "WARNING" => ("#ffc107", "⚠️"),
                _ => ("#dc3545", "❌"),
            };
            format!(
                "<tr><td>{}</td><td style=\"color: {};\">{} {} (${:.2}, {}s ago)</td></tr>",
                name, color, icon, feed.status, feed.last_price, feed.last_update_secs
            )
        };
        
        let warnings_html = if r.warnings.is_empty() {
            "<p style=\"color: #28a745;\">No warnings</p>".to_string()
        } else {
            format!(
                "<ul style=\"color: #ffc107;\">{}</ul>",
                r.warnings.iter().map(|w| format!("<li>{}</li>", w)).collect::<Vec<_>>().join("")
            )
        };
        
        let errors_html = if r.errors_24h.is_empty() {
            "<p style=\"color: #28a745;\">No errors in last 24h</p>".to_string()
        } else {
            format!(
                "<ul style=\"color: #dc3545;\">{}</ul>",
                r.errors_24h.iter().take(10).map(|e| format!("<li>{}</li>", e)).collect::<Vec<_>>().join("")
            )
        };
        
        let issues_html = if r.issues.is_empty() {
            "<p style=\"color: #28a745;\">No action required</p>".to_string()
        } else {
            format!(
                "<ul style=\"color: #dc3545;\">{}</ul>",
                r.issues.iter().map(|i| format!("<li>{}</li>", i)).collect::<Vec<_>>().join("")
            )
        };
        
        let pnl_color = if r.cumulative_stats.total_realized_pnl >= 0.0 { "#28a745" } else { "#dc3545" };
        let pnl_24h_color = if r.trades_24h.net_pnl >= 0.0 { "#28a745" } else { "#dc3545" };
        
        format!(r#"
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 600px; margin: 0 auto; padding: 20px; background: #f5f5f5; }}
        .card {{ background: white; border-radius: 8px; padding: 24px; margin-bottom: 16px; box-shadow: 0 2px 4px rgba(0,0,0,0.1); }}
        .header {{ font-size: 24px; font-weight: bold; margin-bottom: 8px; }}
        .status-badge {{ display: inline-block; padding: 4px 12px; border-radius: 4px; font-weight: bold; }}
        table {{ width: 100%; border-collapse: collapse; margin: 12px 0; }}
        td {{ padding: 8px; border-bottom: 1px solid #eee; }}
        td:first-child {{ color: #666; width: 40%; }}
        .section {{ margin-top: 20px; padding-top: 16px; border-top: 1px solid #eee; }}
        .section-title {{ font-weight: bold; margin-bottom: 12px; }}
    </style>
</head>
<body>
    <div class="card">
        <div class="header">🏥 Daily Health Check</div>
        <p style="color: #666;">{}</p>
        <p><span class="status-badge" style="background: {}; color: white;">{}</span></p>
        
        <div class="section">
            <div class="section-title">Bot Status</div>
            <table>
                <tr><td>Status</td><td>{}</td></tr>
                <tr><td>Uptime</td><td>{:.1} hours</td></tr>
                <tr><td>Memory</td><td>{:.1} MB</td></tr>
                {}
            </table>
        </div>
        
        <div class="section">
            <div class="section-title">24h Summary</div>
            <table>
                <tr><td>Trades Opened</td><td>{}</td></tr>
                <tr><td>Trades Closed</td><td>{}</td></tr>
                <tr><td>Net P&L (24h)</td><td style="color: {};">${:.2}</td></tr>
            </table>
        </div>
        
        <div class="section">
            <div class="section-title">Cumulative Stats</div>
            <table>
                <tr><td>Total Trades</td><td>{}</td></tr>
                <tr><td>Win Rate</td><td>{:.1}%</td></tr>
                <tr><td>Profit Factor</td><td>{:.2}</td></tr>
                <tr><td>Total Realized P&L</td><td style="color: {};">${:.2}</td></tr>
                <tr><td>Current Equity</td><td>${:.2}</td></tr>
            </table>
        </div>
        
        <div class="section">
            <div class="section-title">Agentic Status</div>
            <table>
                <tr><td>SelfOptimizer</td><td>{}/{} trades until activation</td></tr>
                <tr><td>Health Status</td><td>{}</td></tr>
                <tr><td>Adaptive Multiplier</td><td>{:.2}x</td></tr>
            </table>
        </div>
        
        <div class="section">
            <div class="section-title">Data Feed Status</div>
            <table>
                {}
                {}
                {}
            </table>
        </div>
        
        <div class="section">
            <div class="section-title">⚠️ Warnings</div>
            {}
        </div>
        
        <div class="section">
            <div class="section-title">❌ Errors (Last 24h)</div>
            {}
        </div>
        
        <div class="section" style="background: {}; padding: 16px; border-radius: 8px; margin-top: 20px;">
            <div class="section-title" style="color: white;">📋 Action Items</div>
            <div style="color: white;">
                {}
            </div>
        </div>
    </div>
    
    <p style="text-align: center; color: #999; font-size: 12px;">
        WIF Basis Trading Bot • Health check sent at 7:00 AM CST
    </p>
</body>
</html>
        "#,
            r.date,
            status_color, status_text,
            r.bot_status,
            r.uptime_hours,
            r.memory_mb,
            position_html,
            r.trades_24h.opened,
            r.trades_24h.closed,
            pnl_24h_color, r.trades_24h.net_pnl,
            r.cumulative_stats.total_trades,
            r.cumulative_stats.win_rate * 100.0,
            r.cumulative_stats.profit_factor,
            pnl_color, r.cumulative_stats.total_realized_pnl,
            r.cumulative_stats.current_equity,
            r.agentic_status.self_optimizer_trades,
            r.agentic_status.self_optimizer_threshold,
            r.agentic_status.health_status,
            r.agentic_status.adaptive_multiplier,
            feed_status_html("Pyth", &r.data_feed_status.pyth),
            feed_status_html("Drift", &r.data_feed_status.drift),
            feed_status_html("Jupiter", &r.data_feed_status.jupiter),
            warnings_html,
            errors_html,
            status_color,
            issues_html
        )
    }
    
    /// Format critical alert as HTML
    fn format_critical_alert(&self, alert: &CriticalAlert) -> String {
        let value_html = alert.value
            .map(|v| format!("<p><strong>Current Value:</strong> {:.4}</p>", v))
            .unwrap_or_default();
        
        let threshold_html = alert.threshold
            .map(|t| format!("<p><strong>Threshold:</strong> {:.4}</p>", t))
            .unwrap_or_default();
        
        format!(r#"
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 600px; margin: 0 auto; padding: 20px; background: #f5f5f5; }}
        .card {{ background: white; border-radius: 8px; padding: 24px; box-shadow: 0 2px 4px rgba(0,0,0,0.1); border-top: 4px solid #dc3545; }}
        .header {{ font-size: 24px; font-weight: bold; color: #dc3545; margin-bottom: 8px; }}
        .alert-box {{ background: #fff3cd; border: 1px solid #ffc107; border-radius: 8px; padding: 16px; margin: 16px 0; }}
        .action-box {{ background: #d4edda; border: 1px solid #28a745; border-radius: 8px; padding: 16px; margin: 16px 0; }}
    </style>
</head>
<body>
    <div class="card">
        <div class="header">🚨 CRITICAL ALERT</div>
        <p style="color: #666;">{}</p>
        
        <div class="alert-box">
            <strong>{}</strong>
            <p>{}</p>
        </div>
        
        {}
        {}
        
        <div class="action-box">
            <strong>Recommended Action</strong>
            <p>{}</p>
        </div>
    </div>
    
    <p style="text-align: center; color: #999; font-size: 12px;">
        WIF Basis Trading Bot - Automated Alert
    </p>
</body>
</html>
        "#,
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC"),
            alert.alert_type,
            alert.message,
            value_html,
            threshold_html,
            alert.recommended_action
        )
    }
    
    /// Legacy method for backward compatibility
    
    /// Send email with custom subject and HTML body (for readiness checker)
    pub async fn send_email_raw(&self, subject: &str, html_body: &str) -> Result<()> {
        self.send_email(subject, html_body).await
    }
    pub async fn should_send_daily_summary(&self) -> bool {
        self.is_daily_summary_time().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_alerter_creation() {
        let alerter = EmailAlerter::new(
            "SG.test",
            "to@test.com",
            "from@test.com"
        );
        assert!(alerter.is_enabled());
    }
}
