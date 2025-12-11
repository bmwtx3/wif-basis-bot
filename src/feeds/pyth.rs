//! Pyth Oracle Price Feed
//!
//! Fetches WIF/USD price from Pyth Network oracle via Hermes API.

use anyhow::Result;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, RwLock};
use tracing::{debug, info, warn};

use crate::config::PythConfig;
use crate::network::event_bus::Event;
use crate::utils::types::{PriceSource, PriceUpdate};

/// Pyth Hermes API response
#[derive(Debug, Deserialize)]
struct HermesPriceFeed {
    id: String,
    price: HermesPrice,
    ema_price: HermesPrice,
}

#[derive(Debug, Deserialize)]
struct HermesPrice {
    price: String,
    conf: String,
    expo: i32,
    publish_time: i64,
}

/// Pyth price feed
pub struct PythFeed {
    /// WIF/USD Pyth price feed ID (hex format for Hermes)
    feed_id: String,
    /// Event sender
    event_tx: broadcast::Sender<Event>,
    /// Is running
    running: Arc<RwLock<bool>>,
    /// Last price
    last_price: Arc<RwLock<Option<f64>>>,
    /// HTTP client
    client: reqwest::Client,
}

impl PythFeed {
    /// Create a new Pyth feed
    pub fn new(config: &PythConfig, event_tx: broadcast::Sender<Event>) -> Self {
        // WIF/USD Pyth price feed ID for Hermes API
        // This is the canonical WIF/USD feed ID
        let feed_id = "0x4ca4beeca86f0d164160323817a4e42b10010a724c2217c6ee41b54cd4cc61fc".to_string();
        
        Self {
            feed_id,
            event_tx,
            running: Arc::new(RwLock::new(false)),
            last_price: Arc::new(RwLock::new(None)),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
        }
    }
    
    /// Start the price feed
    pub async fn start(&self) -> Result<()> {
        *self.running.write().await = true;
        info!("Pyth price feed starting (Hermes API)");
        
        let running = self.running.clone();
        let feed_id = self.feed_id.clone();
        let event_tx = self.event_tx.clone();
        let last_price = self.last_price.clone();
        let client = self.client.clone();
        
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            
            while *running.read().await {
                interval.tick().await;
                
                match Self::fetch_price(&client, &feed_id).await {
                    Ok((price, confidence)) => {
                        debug!("Pyth WIF/USD price: ${:.4} (conf: {:.4})", price, confidence);
                        
                        *last_price.write().await = Some(price);
                        
                        let update = PriceUpdate {
                            source: PriceSource::Pyth,
                            price,
                            confidence: Some(confidence),
                            timestamp: chrono::Utc::now().timestamp_millis(),
                        };
                        
                        let _ = event_tx.send(Event::SpotPriceUpdate(update));
                    }
                    Err(e) => {
                        warn!("Failed to fetch Pyth price: {}", e);
                    }
                }
            }
            
            info!("Pyth price feed stopped");
        });
        
        Ok(())
    }
    
    /// Fetch price from Pyth Hermes API
    async fn fetch_price(client: &reqwest::Client, feed_id: &str) -> Result<(f64, f64)> {
        let url = format!(
            "https://hermes.pyth.network/api/latest_price_feeds?ids[]={}",
            feed_id
        );
        
        let response: Vec<HermesPriceFeed> = client
            .get(&url)
            .send()
            .await?
            .json()
            .await?;
        
        if let Some(feed) = response.first() {
            let price: i64 = feed.price.price.parse()?;
            let conf: i64 = feed.price.conf.parse()?;
            let expo = feed.price.expo;
            
            let multiplier = 10_f64.powi(expo);
            let price_f64 = price as f64 * multiplier;
            let conf_f64 = conf as f64 * multiplier;
            
            return Ok((price_f64, conf_f64));
        }
        
        Err(anyhow::anyhow!("No price feed in Pyth response"))
    }
    
    /// Stop the price feed
    pub async fn stop(&self) {
        *self.running.write().await = false;
        info!("Pyth price feed stopping");
    }
    
    /// Get last known price
    pub async fn get_last_price(&self) -> Option<f64> {
        *self.last_price.read().await
    }
    
    /// Check if feed is running
    pub async fn is_running(&self) -> bool {
        *self.running.read().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pyth_feed_creation() {
        let config = PythConfig {
            sol_usd_feed: "H6ARHf6YXhGYeQfUzQNGk6rDNnLBQKrenN712K4AQJEG".to_string(),
        };
        let (tx, _) = broadcast::channel(10);
        let feed = PythFeed::new(&config, tx);
        assert!(feed.feed_id.starts_with("0x"));
    }
}
