//! Drift Protocol Price Feed
//!
//! Fetches perp market data from Drift Protocol DLOB API including
//! mark price, oracle price, and orderbook data.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, RwLock};
use tracing::{debug, info, warn};

use crate::config::DriftConfig;
use crate::network::event_bus::Event;
use crate::utils::types::{PriceSource, PriceUpdate};

/// Drift DLOB L2 response
#[derive(Debug, Deserialize)]
pub struct DriftL2Response {
    #[serde(rename = "marketName")]
    pub market_name: String,
    #[serde(rename = "marketType")]
    pub market_type: String,
    #[serde(rename = "marketIndex")]
    pub market_index: u16,
    #[serde(rename = "markPrice")]
    pub mark_price: String,
    #[serde(rename = "bestBidPrice")]
    pub best_bid_price: String,
    #[serde(rename = "bestAskPrice")]
    pub best_ask_price: String,
    pub oracle: i64,
    #[serde(rename = "oracleData")]
    pub oracle_data: OracleData,
    pub bids: Vec<OrderLevel>,
    pub asks: Vec<OrderLevel>,
}

#[derive(Debug, Deserialize)]
pub struct OracleData {
    pub price: String,
    pub slot: String,
    pub confidence: String,
    #[serde(rename = "hasSufficientNumberOfDataPoints")]
    pub has_sufficient_data: bool,
}

#[derive(Debug, Deserialize)]
pub struct OrderLevel {
    pub price: String,
    pub size: String,
}

/// Drift price feed
pub struct DriftFeed {
    /// Program ID
    program_id: String,
    /// Market index (0 = WIF-PERP)
    market_index: u16,
    /// Event sender
    event_tx: broadcast::Sender<Event>,
    /// Is running
    running: Arc<RwLock<bool>>,
    /// Last mark price
    last_mark_price: Arc<RwLock<Option<f64>>>,
    /// Last index price (oracle)
    last_index_price: Arc<RwLock<Option<f64>>>,
    /// Last funding rate
    last_funding_rate: Arc<RwLock<Option<f64>>>,
    /// HTTP client
    client: reqwest::Client,
}

impl DriftFeed {
    /// Create a new Drift feed
    pub fn new(config: &DriftConfig, event_tx: broadcast::Sender<Event>) -> Self {
        Self {
            program_id: config.program_id.clone(),
            market_index: config.market_index,
            event_tx,
            running: Arc::new(RwLock::new(false)),
            last_mark_price: Arc::new(RwLock::new(None)),
            last_index_price: Arc::new(RwLock::new(None)),
            last_funding_rate: Arc::new(RwLock::new(None)),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
        }
    }
    
    /// Start the price feed
    pub async fn start(&self) -> Result<()> {
        *self.running.write().await = true;
        info!("Drift price feed starting for market index {} (DLOB API)", self.market_index);
        
        let running = self.running.clone();
        let market_index = self.market_index;
        let event_tx = self.event_tx.clone();
        let last_mark_price = self.last_mark_price.clone();
        let last_index_price = self.last_index_price.clone();
        let last_funding_rate = self.last_funding_rate.clone();
        let client = self.client.clone();
        
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            
            while *running.read().await {
                interval.tick().await;
                
                match Self::fetch_l2_data(&client, market_index).await {
                    Ok(data) => {
                        // Parse mark price (in PRICE_PRECISION = 1e6)
                        if let Ok(mark_raw) = data.mark_price.parse::<i64>() {
                            let mark = mark_raw as f64 / 1_000_000.0;
                            debug!("Drift WIF-PERP mark price: ${:.4}", mark);
                            *last_mark_price.write().await = Some(mark);
                            
                            let update = PriceUpdate {
                                source: PriceSource::DriftMark,
                                price: mark,
                                confidence: None,
                                timestamp: chrono::Utc::now().timestamp_millis(),
                            };
                            let _ = event_tx.send(Event::PerpMarkPriceUpdate(update));
                        }
                        
                        // Parse oracle price (index price)
                        if let Ok(oracle_raw) = data.oracle_data.price.parse::<i64>() {
                            let oracle = oracle_raw as f64 / 1_000_000.0;
                            debug!("Drift WIF-PERP oracle price: ${:.4}", oracle);
                            *last_index_price.write().await = Some(oracle);
                            
                            let update = PriceUpdate {
                                source: PriceSource::DriftIndex,
                                price: oracle,
                                confidence: None,
                                timestamp: chrono::Utc::now().timestamp_millis(),
                            };
                            let _ = event_tx.send(Event::PerpIndexPriceUpdate(update));
                        }
                        
                        // Calculate implied funding from mark-oracle spread
                        // This is an approximation; real funding is calculated on-chain
                        if let (Some(mark), Some(oracle)) = (
                            *last_mark_price.read().await,
                            *last_index_price.read().await
                        ) {
                            // Funding rate approximation: (mark - oracle) / oracle * 24 * 365 / 8
                            // (8-hour funding periods, annualized)
                            let spread = (mark - oracle) / oracle;
                            let funding_rate = spread; // Raw spread per 8-hour period
                            
                            debug!("Drift implied funding APR: {:.2}%", funding_rate * 100.0);
                            *last_funding_rate.write().await = Some(funding_rate);
                            
                            let _ = event_tx.send(Event::FundingRateUpdate {
                                rate: funding_rate,
                                timestamp: chrono::Utc::now().timestamp_millis(),
                            });
                        }
                    }
                    Err(e) => {
                        warn!("Failed to fetch Drift market data: {}", e);
                    }
                }
            }
            
            info!("Drift price feed stopped");
        });
        
        Ok(())
    }
    
    /// Fetch L2 orderbook data from Drift DLOB API
    async fn fetch_l2_data(
        client: &reqwest::Client,
        market_index: u16,
    ) -> Result<DriftL2Response> {
        let url = format!(
            "https://dlob.drift.trade/l2?marketIndex={}&marketType=perp",
            market_index
        );
        
        let response: DriftL2Response = client
            .get(&url)
            .send()
            .await?
            .json()
            .await?;
        
        Ok(response)
    }
    
    /// Stop the price feed
    pub async fn stop(&self) {
        *self.running.write().await = false;
        info!("Drift price feed stopping");
    }
    
    /// Get last mark price
    pub async fn get_last_mark_price(&self) -> Option<f64> {
        *self.last_mark_price.read().await
    }
    
    /// Get last index price
    pub async fn get_last_index_price(&self) -> Option<f64> {
        *self.last_index_price.read().await
    }
    
    /// Get last funding rate
    pub async fn get_last_funding_rate(&self) -> Option<f64> {
        *self.last_funding_rate.read().await
    }
    
    /// Check if feed is running
    pub async fn is_running(&self) -> bool {
        *self.running.read().await
    }
}

// Legacy types for compatibility
#[derive(Debug, Serialize, Deserialize)]
pub struct DriftMarketData {
    #[serde(rename = "marketIndex")]
    pub market_index: u16,
    #[serde(rename = "marketName")]
    pub market_name: Option<String>,
    #[serde(rename = "markPrice")]
    pub mark_price: Option<String>,
    #[serde(rename = "indexPrice")]
    pub index_price: Option<String>,
    #[serde(rename = "fundingRate")]
    pub funding_rate: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DriftApiResponse {
    pub success: bool,
    pub data: Option<DriftMarketData>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_drift_feed_creation() {
        let config = DriftConfig {
            program_id: "dRiftyHA39MWEi3m9aunc5MzRF1JYuBsbn6VPcn33UH".to_string(),
            market_index: 0,
        };
        let (tx, _) = broadcast::channel(10);
        let feed = DriftFeed::new(&config, tx);
        assert_eq!(feed.market_index, 0);
    }
}
