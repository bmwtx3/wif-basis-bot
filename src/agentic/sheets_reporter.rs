//! Google Sheets Real-Time Reporter
//!
//! Sends trade data, performance metrics, and system events
//! to Google Sheets via webhook for real-time monitoring.

use anyhow::Result;
use reqwest::{Client, redirect};
use serde::Serialize;
use tracing::{debug, error, info, warn};
/// Get current timestamp in Central Standard Time (UTC-6) with 12-hour format
fn cst_timestamp() -> String {
    use chrono::{Utc, FixedOffset, TimeZone};
    let cst = FixedOffset::west_opt(6 * 3600).unwrap(); // UTC-6
    let now_cst = Utc::now().with_timezone(&cst);
    now_cst.format("%Y-%m-%d %I:%M:%S %p CST").to_string()
}



/// Google Sheets webhook reporter
pub struct SheetsReporter {
    /// HTTP client
    client: Client,
    /// Webhook URL
    webhook_url: String,
    /// Is enabled
    enabled: bool,
    /// Max retries
    max_retries: u32,
}

/// Row types for different sheets
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
pub enum SheetRow {
    #[serde(rename = "trade")]
    Trade(TradeRow),
    
    #[serde(rename = "pnl")]
    Pnl(PnlRow),
    
    #[serde(rename = "performance")]
    Performance(PerformanceRow),
    
    #[serde(rename = "event")]
    Event(EventRow),
    
    #[serde(rename = "position")]
    Position(PositionRow),
    
    #[serde(rename = "funding")]
    Funding(FundingRow),
    
    #[serde(rename = "alert")]
    Alert(AlertRow),
}

/// Trade row - for TRADES tab
#[derive(Debug, Clone, Serialize)]
pub struct TradeRow {
    pub timestamp: String,
    pub trade_id: String,
    pub action: String,           // OPEN or CLOSE
    pub status: String,           // CONTANGO or BACKWARDATION
    pub direction: String,        // LONG_SPOT or SHORT_SPOT
    pub size_sol: f64,
    pub size_usd: f64,            // size_sol * spot_price
    pub spot_price: f64,
    pub perp_price: f64,
    pub basis_pct: f64,
    pub funding_apr: f64,
    // Close-only fields
    pub spot_pnl: Option<f64>,
    pub perp_pnl: Option<f64>,
    pub funding_pnl: Option<f64>,
    pub total_pnl: Option<f64>,
    pub roi_pct: Option<f64>,
    pub hold_hours: Option<f64>,
    pub close_reason: Option<String>,
    // Sizing fields
    pub kelly_fraction: f64,
    pub confidence: f64,
}

/// PnL row - for PNL tab (sent every 15 minutes)
#[derive(Debug, Clone, Serialize)]
pub struct PnlRow {
    pub timestamp: String,
    pub status: String,           // CONTANGO or BACKWARDATION
    pub direction: String,        // LONG_SPOT or SHORT_SPOT
    pub size_sol: f64,
    pub entry_price: f64,         // spot entry
    pub current_price: f64,       // current spot
    pub unrealized_pnl: f64,      // current open position P&L
    pub realized_pnl: f64,        // ALL TIME total from all closed trades
    pub total_pnl: f64,           // unrealized + realized
    pub funding_collected: f64,   // this position's funding so far
    pub hold_hours: f64,
    pub current_equity: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerformanceRow {
    pub timestamp: String,
    pub total_trades: u32,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub net_pnl: f64,
    pub gross_profit: f64,
    pub gross_loss: f64,
    pub avg_win: f64,
    pub avg_loss: f64,
    pub sharpe_ratio: f64,
    pub max_drawdown: f64,
    pub current_streak: i32,
    pub best_trade: f64,
    pub worst_trade: f64,
    pub kelly_fraction: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventRow {
    pub timestamp: String,
    pub event_type: String,
    pub description: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PositionRow {
    pub timestamp: String,
    pub has_position: bool,
    pub size_sol: f64,
    pub entry_price: f64,
    pub current_price: f64,
    pub unrealized_pnl: f64,
    pub funding_collected: f64,
    pub hold_hours: f64,
    pub hedge_ratio: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FundingRow {
    pub timestamp: String,
    pub funding_rate: f64,
    pub funding_apr: f64,
    pub spot_price: f64,
    pub perp_price: f64,
    pub basis_pct: f64,
    pub velocity: f64,
    pub predicted_8h_apr: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlertRow {
    pub timestamp: String,
    pub severity: String,
    pub alert_type: String,
    pub message: String,
    pub value: Option<f64>,
    pub threshold: Option<f64>,
}

impl SheetsReporter {
    /// Create from environment variable
    ///
    /// Set GOOGLE_SHEETS_WEBHOOK to your Apps Script webhook URL
    pub fn from_env() -> Option<Self> {
        let webhook_url = std::env::var("GOOGLE_SHEETS_WEBHOOK").ok()?;
        
        info!("Google Sheets reporter enabled");
        
        Some(Self {
            client: Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .redirect(redirect::Policy::none())
                .build()
                .unwrap_or_default(),
            webhook_url,
            enabled: true,
            max_retries: 3,
        })
    }
    
    /// Create with explicit URL
    pub fn new(webhook_url: &str) -> Self {
        Self {
            client: Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .redirect(redirect::Policy::none())
                .build()
                .unwrap_or_default(),
            webhook_url: webhook_url.to_string(),
            enabled: true,
            max_retries: 3,
        }
    }
    
    /// Check if reporter is enabled
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    
    /// Send a row to Google Sheets
    pub async fn send(&self, row: SheetRow) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        
        let mut last_err = None;
        
        for attempt in 1..=self.max_retries {
            match self.send_once(&row).await {
                Ok(_) => {
                    debug!("Sent row to Google Sheets");
                    return Ok(());
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                    if attempt < self.max_retries {
                        warn!("Sheets webhook attempt {} failed, retrying...", attempt);
                        tokio::time::sleep(std::time::Duration::from_millis(500 * attempt as u64)).await;
                    }
                }
            }
        }
        
        let err = last_err.unwrap_or_else(|| "Unknown error".to_string());
        error!("Failed to send to Google Sheets: {}", err);
        Err(anyhow::anyhow!("Webhook failed: {}", err))
    }
    
    async fn send_once(&self, row: &SheetRow) -> Result<()> {
        let json = serde_json::to_string(row)?;
        debug!("Sending to Sheets: {}", json);
        
        let response = self.client
            .post(&self.webhook_url)
            .json(row)
            .send()
            .await?;
        
        let status = response.status();
        // Google Apps Script returns 302 redirect on success
        if !status.is_success() && !status.is_redirection() {
            return Err(anyhow::anyhow!("HTTP {}", response.status()));
        }
        
        Ok(())
    }
    
    // === Convenience methods ===
    
    /// Report trade open to TRADES tab
    pub async fn report_trade_open(
        &self,
        trade_id: &str,
        status: &str,          // CONTANGO or BACKWARDATION  
        direction: &str,       // LONG_SPOT or SHORT_SPOT
        size_sol: f64,
        spot_price: f64,
        perp_price: f64,
        basis_pct: f64,
        funding_apr: f64,
        kelly_fraction: f64,
        confidence: f64,
    ) -> Result<()> {
        let row = SheetRow::Trade(TradeRow {
            timestamp: cst_timestamp(),
            trade_id: trade_id.to_string(),
            action: "OPEN".to_string(),
            status: status.to_string(),
            direction: direction.to_string(),
            size_sol,
            size_usd: size_sol * spot_price,
            spot_price,
            perp_price,
            basis_pct,
            funding_apr,
            spot_pnl: None,
            perp_pnl: None,
            funding_pnl: None,
            total_pnl: None,
            roi_pct: None,
            hold_hours: None,
            close_reason: None,
            kelly_fraction,
            confidence,
        });
        
        info!("SHEETS JSON (trade open): {}", serde_json::to_string(&row).unwrap_or_default());
        self.send(row).await
    }
    
    /// Report trade close to TRADES tab with P&L breakdown
    pub async fn report_trade_close(
        &self,
        trade_id: &str,
        status: &str,          // CONTANGO or BACKWARDATION
        direction: &str,       // LONG_SPOT or SHORT_SPOT
        size_sol: f64,
        spot_price: f64,
        perp_price: f64,
        basis_pct: f64,
        spot_pnl: f64,
        perp_pnl: f64,
        funding_pnl: f64,
        total_pnl: f64,
        roi_pct: f64,
        hold_hours: f64,
        close_reason: &str,
    ) -> Result<()> {
        let row = SheetRow::Trade(TradeRow {
            timestamp: cst_timestamp(),
            trade_id: trade_id.to_string(),
            action: "CLOSE".to_string(),
            status: status.to_string(),
            direction: direction.to_string(),
            size_sol,
            size_usd: size_sol * spot_price,
            spot_price,
            perp_price,
            basis_pct,
            funding_apr: 0.0,
            spot_pnl: Some(spot_pnl),
            perp_pnl: Some(perp_pnl),
            funding_pnl: Some(funding_pnl),
            total_pnl: Some(total_pnl),
            roi_pct: Some(roi_pct),
            hold_hours: Some(hold_hours),
            close_reason: Some(close_reason.to_string()),
            kelly_fraction: 0.0,
            confidence: 0.0,
        });
        
        info!("SHEETS JSON (trade close): {}", serde_json::to_string(&row).unwrap_or_default());
        self.send(row).await
    }
    
    /// Report P&L to PNL tab (call every 15 minutes)
    pub async fn report_pnl(
        &self,
        status: &str,          // CONTANGO or BACKWARDATION
        direction: &str,       // LONG_SPOT or SHORT_SPOT
        size_sol: f64,
        entry_price: f64,
        current_price: f64,
        unrealized_pnl: f64,
        realized_pnl: f64,
        funding_collected: f64,
        hold_hours: f64,
        current_equity: f64,
    ) -> Result<()> {
        let row = SheetRow::Pnl(PnlRow {
            timestamp: cst_timestamp(),
            status: status.to_string(),
            direction: direction.to_string(),
            size_sol,
            entry_price,
            current_price,
            unrealized_pnl,
            realized_pnl,
            total_pnl: unrealized_pnl + realized_pnl,
            funding_collected,
            hold_hours,
            current_equity,
        });
        
        info!("SHEETS JSON (pnl): {}", serde_json::to_string(&row).unwrap_or_default());
        self.send(row).await
    }
    
    pub async fn report_event(
        &self,
        event_type: &str,
        description: &str,
        from_state: Option<&str>,
        to_state: Option<&str>,
    ) -> Result<()> {
        self.send(SheetRow::Event(EventRow {
            timestamp: chrono::Utc::now().to_rfc3339(),
            event_type: event_type.to_string(),
            description: description.to_string(),
            from_state: from_state.map(|s| s.to_string()),
            to_state: to_state.map(|s| s.to_string()),
        })).await
    }
    
    pub async fn report_alert(
        &self,
        severity: &str,
        alert_type: &str,
        message: &str,
        value: Option<f64>,
        threshold: Option<f64>,
    ) -> Result<()> {
        self.send(SheetRow::Alert(AlertRow {
            timestamp: chrono::Utc::now().to_rfc3339(),
            severity: severity.to_string(),
            alert_type: alert_type.to_string(),
            message: message.to_string(),
            value,
            threshold,
        })).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trade_row_serialization() {
        let row = SheetRow::Trade(TradeRow {
            timestamp: "2024-01-01 00:00:00 UTC".to_string(),
            trade_id: "test-123".to_string(),
            action: "OPEN".to_string(),
            status: "CONTANGO".to_string(),
            direction: "LONG_SPOT".to_string(),
            size_sol: 100.0,
            size_usd: 15000.0,
            spot_price: 150.0,
            perp_price: 150.5,
            basis_pct: 0.33,
            funding_apr: 18.5,
            spot_pnl: None,
            perp_pnl: None,
            funding_pnl: None,
            total_pnl: None,
            roi_pct: None,
            hold_hours: None,
            close_reason: None,
            kelly_fraction: 0.25,
            confidence: 0.85,
        });
        
        let json = serde_json::to_string(&row).unwrap();
        assert!(json.contains("\"type\":\"trade\""));
        assert!(json.contains("\"status\":\"CONTANGO\""));
        assert!(json.contains("\"size_usd\":15000"));
    }
    
    #[test]
    fn test_pnl_row_serialization() {
        let row = SheetRow::Pnl(PnlRow {
            timestamp: "2024-01-01 00:00:00 UTC".to_string(),
            status: "BACKWARDATION".to_string(),
            direction: "SHORT_SPOT".to_string(),
            size_sol: 50.0,
            entry_price: 140.0,
            current_price: 142.0,
            unrealized_pnl: 25.50,
            realized_pnl: 100.0,
            total_pnl: 125.50,
            funding_collected: 5.25,
            hold_hours: 2.5,
            current_equity: 10125.50,
        });
        
        let json = serde_json::to_string(&row).unwrap();
        assert!(json.contains("\"type\":\"pnl\""));
        assert!(json.contains("\"status\":\"BACKWARDATION\""));
    }
}
