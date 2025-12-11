//! Historical Data Fetcher
//!
//! Fetches historical funding rates, spot prices, and calculates basis spreads
//! for backtesting. Data sources:
//! - Drift S3 for funding rate history
//! - CoinGecko/Pyth for spot price history

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use tokio::fs;
use tracing::{info, warn, debug};

/// Historical data point combining all relevant information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoricalDataPoint {
    pub timestamp: i64,
    pub spot_price: f64,
    pub perp_price: f64,
    pub basis_spread_pct: f64,
    pub funding_rate: f64,
    pub funding_apr: f64,
}

/// Funding rate data point from Drift
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FundingDataPoint {
    pub timestamp: i64,
    pub funding_rate: f64,
    pub funding_apr: f64,
    pub oracle_price: f64,
}

/// Spot price data point
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotPricePoint {
    pub timestamp: i64,
    pub price: f64,
    pub volume: Option<f64>,
}

/// Response from CoinGecko market chart API
#[derive(Debug, Deserialize)]
struct CoinGeckoMarketChart {
    prices: Vec<Vec<f64>>,
    market_caps: Option<Vec<Vec<f64>>>,
    total_volumes: Option<Vec<Vec<f64>>>,
}

/// Response from Drift funding rate API
#[derive(Debug, Deserialize)]
struct DriftFundingResponse {
    data: Vec<DriftFundingRecord>,
}

#[derive(Debug, Deserialize)]
struct DriftFundingRecord {
    ts: i64,
    #[serde(rename = "fundingRate")]
    funding_rate: String,
    #[serde(rename = "oraclePrice")]
    oracle_price: Option<String>,
}

pub struct DataFetcher {
    data_dir: String,
    client: reqwest::Client,
}

impl DataFetcher {
    pub fn new(data_dir: &str) -> Self {
        Self {
            data_dir: data_dir.to_string(),
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(60))
                .build()
                .unwrap(),
        }
    }

    /// Fetch all historical data for backtesting
    pub async fn fetch_historical_data(
        &self,
        start_date: DateTime<Utc>,
        end_date: DateTime<Utc>,
    ) -> Result<Vec<HistoricalDataPoint>> {
        info!(
            "Fetching historical data from {} to {}",
            start_date.format("%Y-%m-%d"),
            end_date.format("%Y-%m-%d")
        );

        // Check for cached data first
        let cache_path = format!("{}/historical_data.json", self.data_dir);
        if let Ok(cached) = self.load_cached_data(&cache_path).await {
            let cached_start = cached.first().map(|d| d.timestamp).unwrap_or(0);
            let cached_end = cached.last().map(|d| d.timestamp).unwrap_or(0);

            if cached_start <= start_date.timestamp() * 1000 && cached_end >= end_date.timestamp() * 1000 {
                info!("Using cached historical data ({} points)", cached.len());
                return Ok(cached);
            }
        }

        // Fetch spot prices
        let spot_prices = self.fetch_spot_prices(start_date, end_date).await?;
        info!("Fetched {} spot price points", spot_prices.len());

        // Fetch funding rates
        let funding_rates = self.fetch_funding_rates(start_date, end_date).await?;
        info!("Fetched {} funding rate points", funding_rates.len());

        // Merge data
        let historical_data = self.merge_data(spot_prices, funding_rates)?;
        info!("Merged into {} historical data points", historical_data.len());

        // Cache the data
        self.save_cached_data(&cache_path, &historical_data).await?;

        Ok(historical_data)
    }

    /// Fetch SOL spot prices from CoinGecko
    async fn fetch_spot_prices(
        &self,
        start_date: DateTime<Utc>,
        end_date: DateTime<Utc>,
    ) -> Result<Vec<SpotPricePoint>> {
        let mut all_prices = Vec::new();

        // CoinGecko limits to 90 days per request, so we need to chunk
        let mut current_start = start_date;

        while current_start < end_date {
            let current_end = (current_start + Duration::days(89)).min(end_date);

            let url = format!(
                "https://api.coingecko.com/api/v3/coins/solana/market_chart/range?vs_currency=usd&from={}&to={}",
                current_start.timestamp(),
                current_end.timestamp()
            );

            debug!("Fetching spot prices: {} to {}",
                current_start.format("%Y-%m-%d"),
                current_end.format("%Y-%m-%d")
            );

            match self.client.get(&url).send().await {
                Ok(response) => {
                    if response.status().is_success() {
                        let data: CoinGeckoMarketChart = response.json().await?;

                        for price_point in data.prices {
                            if price_point.len() >= 2 {
                                all_prices.push(SpotPricePoint {
                                    timestamp: price_point[0] as i64,
                                    price: price_point[1],
                                    volume: None,
                                });
                            }
                        }
                    } else {
                        warn!("CoinGecko API returned status: {}", response.status());
                    }
                }
                Err(e) => {
                    warn!("Failed to fetch spot prices: {}", e);
                }
            }

            current_start = current_end;

            // Rate limiting
            tokio::time::sleep(tokio::time::Duration::from_millis(1500)).await;
        }

        Ok(all_prices)
    }

    /// Fetch funding rates from Drift
    async fn fetch_funding_rates(
        &self,
        start_date: DateTime<Utc>,
        end_date: DateTime<Utc>,
    ) -> Result<Vec<FundingDataPoint>> {
        let mut all_funding = Vec::new();

        // Try Drift's public API first
        let url = format!(
            "https://mainnet-beta.api.drift.trade/fundingRates?marketIndex=0&from={}&to={}",
            start_date.timestamp() * 1000,
            end_date.timestamp() * 1000
        );

        match self.client.get(&url).send().await {
            Ok(response) => {
                if response.status().is_success() {
                    let text = response.text().await?;
                    if let Ok(data) = serde_json::from_str::<DriftFundingResponse>(&text) {
                        for record in data.data {
                            let rate: f64 = record.funding_rate.parse().unwrap_or(0.0);
                            let oracle: f64 = record.oracle_price
                                .and_then(|p| p.parse().ok())
                                .unwrap_or(0.0);

                            // Funding rate is per 8-hour period
                            // APR = rate * 3 * 365 * 100
                            let apr = rate * 3.0 * 365.0 * 100.0;

                            all_funding.push(FundingDataPoint {
                                timestamp: record.ts,
                                funding_rate: rate,
                                funding_apr: apr,
                                oracle_price: oracle,
                            });
                        }
                    }
                }
            }
            Err(e) => {
                warn!("Failed to fetch from Drift API: {}", e);
            }
        }

        // If we got no data, generate synthetic data for testing
        if all_funding.is_empty() {
            warn!("No funding data from API, generating synthetic data for backtesting");
            all_funding = self.generate_synthetic_funding_data(start_date, end_date)?;
        }

        Ok(all_funding)
    }

    /// Generate synthetic funding data for testing when API is unavailable
    fn generate_synthetic_funding_data(
        &self,
        start_date: DateTime<Utc>,
        end_date: DateTime<Utc>,
    ) -> Result<Vec<FundingDataPoint>> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let mut data = Vec::new();

        // Generate 8-hour funding periods
        let mut current = start_date;
        let mut trend: f64 = 0.0;

        while current < end_date {
            // Random walk with mean reversion
            trend = trend * 0.95 + rng.gen_range(-0.0005..0.0005);
            let noise = rng.gen_range(-0.0003..0.0003);
            let rate = (trend + noise).clamp(-0.01, 0.01);

            // Simulate realistic funding patterns (higher during bull runs)
            let base_price = 100.0 + (current.timestamp() as f64 / 86400.0 / 30.0).sin() * 50.0;

            data.push(FundingDataPoint {
                timestamp: current.timestamp() * 1000,
                funding_rate: rate,
                funding_apr: rate * 3.0 * 365.0 * 100.0,
                oracle_price: base_price + rng.gen_range(-5.0..5.0),
            });

            current = current + Duration::hours(8);
        }

        Ok(data)
    }

    /// Merge spot prices and funding rates into unified data points
    fn merge_data(
        &self,
        spot_prices: Vec<SpotPricePoint>,
        funding_rates: Vec<FundingDataPoint>,
    ) -> Result<Vec<HistoricalDataPoint>> {
        // Create a map of spot prices by hour
        let mut spot_by_hour: BTreeMap<i64, f64> = BTreeMap::new();
        for sp in spot_prices {
            let hour_ts = (sp.timestamp / 3600000) * 3600000; // Round to hour
            spot_by_hour.insert(hour_ts, sp.price);
        }

        // Create a map of funding rates
        let mut funding_by_ts: BTreeMap<i64, FundingDataPoint> = BTreeMap::new();
        for fr in funding_rates {
            funding_by_ts.insert(fr.timestamp, fr);
        }

        // Merge data points
        let mut historical_data = Vec::new();
        let mut last_funding = FundingDataPoint {
            timestamp: 0,
            funding_rate: 0.0,
            funding_apr: 0.0,
            oracle_price: 100.0,
        };

        for (ts, spot) in &spot_by_hour {
            // Find closest funding data
            if let Some((_, funding)) = funding_by_ts.range(..=*ts).next_back() {
                last_funding = funding.clone();
            }

            let perp_price = if last_funding.oracle_price > 0.0 {
                last_funding.oracle_price
            } else {
                *spot * (1.0 + last_funding.funding_rate * 0.1) // Estimate perp from spot
            };

            let basis_spread_pct = if *spot > 0.0 {
                ((perp_price - spot) / spot) * 100.0
            } else {
                0.0
            };

            historical_data.push(HistoricalDataPoint {
                timestamp: *ts,
                spot_price: *spot,
                perp_price,
                basis_spread_pct,
                funding_rate: last_funding.funding_rate,
                funding_apr: last_funding.funding_apr,
            });
        }

        // Sort by timestamp
        historical_data.sort_by_key(|d| d.timestamp);

        Ok(historical_data)
    }

    /// Load cached data from file
    async fn load_cached_data(&self, path: &str) -> Result<Vec<HistoricalDataPoint>> {
        let content = fs::read_to_string(path).await?;
        let data: Vec<HistoricalDataPoint> = serde_json::from_str(&content)?;
        Ok(data)
    }

    /// Save data to cache file
    async fn save_cached_data(&self, path: &str, data: &[HistoricalDataPoint]) -> Result<()> {
        // Ensure directory exists
        if let Some(parent) = Path::new(path).parent() {
            fs::create_dir_all(parent).await.ok();
        }

        let content = serde_json::to_string_pretty(data)?;
        fs::write(path, content).await?;
        info!("Cached {} historical data points to {}", data.len(), path);
        Ok(())
    }

    /// Get data directory path
    pub fn data_dir(&self) -> &str {
        &self.data_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_synthetic_data_generation() {
        let fetcher = DataFetcher::new("data/test");
        let start = Utc::now() - Duration::days(30);
        let end = Utc::now();

        let data = fetcher.generate_synthetic_funding_data(start, end).unwrap();
        assert!(!data.is_empty());

        // Should have ~90 8-hour periods in 30 days
        assert!(data.len() > 80);
    }
}
