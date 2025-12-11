//! Risk Profiles
//!
//! Three scenario-based guardrail profiles:
//! - Conservative: Lowest drawdown, Sharpe > 1.5
//! - Moderate: Balanced return/risk, Sharpe > 1.2
//! - Aggressive: Maximum return, Sharpe > 1.0

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::fs;
use tracing::{info, warn};

use super::optimizer::{ParameterSet, OptimizationResult, OptimizationConstraints, ParameterOptimizer};
use super::data_fetcher::HistoricalDataPoint;

/// Profile type identifier
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileType {
    Conservative,
    Moderate,
    Aggressive,
}

impl ProfileType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProfileType::Conservative => "conservative",
            ProfileType::Moderate => "moderate",
            ProfileType::Aggressive => "aggressive",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "conservative" => Some(ProfileType::Conservative),
            "moderate" => Some(ProfileType::Moderate),
            "aggressive" => Some(ProfileType::Aggressive),
            _ => None,
        }
    }
}

impl std::fmt::Display for ProfileType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Expected performance metrics for a profile
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileMetrics {
    pub expected_return_pct: f64,
    pub expected_sharpe: f64,
    pub expected_sortino: f64,
    pub expected_max_drawdown_pct: f64,
    pub expected_win_rate_pct: f64,
    pub expected_profit_factor: f64,
    pub expected_trades_per_month: f64,
}

impl Default for ProfileMetrics {
    fn default() -> Self {
        Self {
            expected_return_pct: 0.0,
            expected_sharpe: 0.0,
            expected_sortino: 0.0,
            expected_max_drawdown_pct: 0.0,
            expected_win_rate_pct: 0.0,
            expected_profit_factor: 0.0,
            expected_trades_per_month: 0.0,
        }
    }
}

/// Complete risk profile with parameters and expected metrics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskProfile {
    pub profile_type: ProfileType,
    pub name: String,
    pub description: String,
    pub params: ParameterSet,
    pub metrics: ProfileMetrics,
    pub created_at: i64,
    pub validated: bool,
}

impl RiskProfile {
    /// Create default conservative profile
    pub fn default_conservative() -> Self {
        Self {
            profile_type: ProfileType::Conservative,
            name: "Conservative".to_string(),
            description: "Lowest drawdown, highest Sharpe ratio. No leverage.".to_string(),
            params: ParameterSet {
                min_basis_spread_pct: 0.08,
                min_funding_apr_pct: 20.0,
                confidence_threshold: 0.8,
                basis_close_threshold_pct: 0.005,
                min_hold_hours: 2.0,
                max_hold_hours: 12.0,
                stop_loss_pct: 2.0,
                max_drawdown_pause_pct: 8.0,
                kelly_fraction: 0.15,
                max_position_pct: 30.0,
                leverage_cap: 1.0,
                leverage_buffer_required: 1000.0,
                no_trade_adjust_minutes: 120.0,
                adjustment_pct: 15.0,
            },
            metrics: ProfileMetrics {
                expected_return_pct: 30.0,
                expected_sharpe: 1.8,
                expected_sortino: 2.5,
                expected_max_drawdown_pct: 6.0,
                expected_win_rate_pct: 65.0,
                expected_profit_factor: 1.8,
                expected_trades_per_month: 8.0,
            },
            created_at: chrono::Utc::now().timestamp(),
            validated: false,
        }
    }

    /// Create default moderate profile
    pub fn default_moderate() -> Self {
        Self {
            profile_type: ProfileType::Moderate,
            name: "Moderate".to_string(),
            description: "Balanced return/risk. Up to 1.5x leverage on profits.".to_string(),
            params: ParameterSet {
                min_basis_spread_pct: 0.05,
                min_funding_apr_pct: 15.0,
                confidence_threshold: 0.7,
                basis_close_threshold_pct: 0.005,
                min_hold_hours: 1.0,
                max_hold_hours: 24.0,
                stop_loss_pct: 3.0,
                max_drawdown_pause_pct: 15.0,
                kelly_fraction: 0.20,
                max_position_pct: 40.0,
                leverage_cap: 1.5,
                leverage_buffer_required: 1000.0,
                no_trade_adjust_minutes: 60.0,
                adjustment_pct: 25.0,
            },
            metrics: ProfileMetrics {
                expected_return_pct: 60.0,
                expected_sharpe: 1.4,
                expected_sortino: 2.0,
                expected_max_drawdown_pct: 12.0,
                expected_win_rate_pct: 60.0,
                expected_profit_factor: 1.5,
                expected_trades_per_month: 15.0,
            },
            created_at: chrono::Utc::now().timestamp(),
            validated: false,
        }
    }

    /// Create default aggressive profile
    pub fn default_aggressive() -> Self {
        Self {
            profile_type: ProfileType::Aggressive,
            name: "Aggressive".to_string(),
            description: "Maximum returns. Up to 2.5x leverage on profits.".to_string(),
            params: ParameterSet {
                min_basis_spread_pct: 0.03,
                min_funding_apr_pct: 10.0,
                confidence_threshold: 0.6,
                basis_close_threshold_pct: 0.01,
                min_hold_hours: 0.5,
                max_hold_hours: 48.0,
                stop_loss_pct: 5.0,
                max_drawdown_pause_pct: 20.0,
                kelly_fraction: 0.30,
                max_position_pct: 50.0,
                leverage_cap: 2.5,
                leverage_buffer_required: 2000.0,
                no_trade_adjust_minutes: 30.0,
                adjustment_pct: 35.0,
            },
            metrics: ProfileMetrics {
                expected_return_pct: 120.0,
                expected_sharpe: 1.1,
                expected_sortino: 1.5,
                expected_max_drawdown_pct: 20.0,
                expected_win_rate_pct: 55.0,
                expected_profit_factor: 1.3,
                expected_trades_per_month: 25.0,
            },
            created_at: chrono::Utc::now().timestamp(),
            validated: false,
        }
    }

    /// Update profile from optimization result
    pub fn from_optimization(profile_type: ProfileType, result: &OptimizationResult) -> Self {
        let (name, description) = match profile_type {
            ProfileType::Conservative => (
                "Conservative".to_string(),
                "Optimized for lowest drawdown (target <8%), Sharpe >1.5".to_string(),
            ),
            ProfileType::Moderate => (
                "Moderate".to_string(),
                "Optimized for balanced risk/return (drawdown <15%), Sharpe >1.2".to_string(),
            ),
            ProfileType::Aggressive => (
                "Aggressive".to_string(),
                "Optimized for maximum return (drawdown <25%), Sharpe >1.0".to_string(),
            ),
        };

        // Average train and test metrics
        let metrics = ProfileMetrics {
            expected_return_pct: (result.train_metrics.total_return_pct + result.test_metrics.total_return_pct) / 2.0,
            expected_sharpe: (result.train_metrics.sharpe_ratio + result.test_metrics.sharpe_ratio) / 2.0,
            expected_sortino: (result.train_metrics.sortino_ratio + result.test_metrics.sortino_ratio) / 2.0,
            expected_max_drawdown_pct: result.train_metrics.max_drawdown_pct.max(result.test_metrics.max_drawdown_pct),
            expected_win_rate_pct: (result.train_metrics.win_rate_pct + result.test_metrics.win_rate_pct) / 2.0,
            expected_profit_factor: (result.train_metrics.profit_factor + result.test_metrics.profit_factor) / 2.0,
            expected_trades_per_month: ((result.train_metrics.total_trades + result.test_metrics.total_trades) / 2) as f64,
        };

        Self {
            profile_type,
            name,
            description,
            params: result.params.clone(),
            metrics,
            created_at: chrono::Utc::now().timestamp(),
            validated: result.passed_validation,
        }
    }
}

/// Optimize all three profiles
pub fn optimize_profiles(
    data: &[HistoricalDataPoint],
    starting_capital: f64,
) -> Result<(RiskProfile, RiskProfile, RiskProfile)> {
    info!("Optimizing Conservative profile...");
    let conservative = optimize_conservative(data, starting_capital)?;

    info!("Optimizing Moderate profile...");
    let moderate = optimize_moderate(data, starting_capital)?;

    info!("Optimizing Aggressive profile...");
    let aggressive = optimize_aggressive(data, starting_capital)?;

    Ok((conservative, moderate, aggressive))
}

fn optimize_conservative(data: &[HistoricalDataPoint], starting_capital: f64) -> Result<RiskProfile> {
    let constraints = OptimizationConstraints {
        target_max_drawdown: 8.0,
        min_sharpe_ratio: 1.5,
        max_leverage: 1.0,
        min_trades: 10,
    };

    let optimizer = ParameterOptimizer::new(50, 20, starting_capital, constraints);
    let results = optimizer.optimize(data)?;

    if let Some(best) = results.first() {
        Ok(RiskProfile::from_optimization(ProfileType::Conservative, best))
    } else {
        warn!("Conservative optimization found no results, using defaults");
        Ok(RiskProfile::default_conservative())
    }
}

fn optimize_moderate(data: &[HistoricalDataPoint], starting_capital: f64) -> Result<RiskProfile> {
    let constraints = OptimizationConstraints {
        target_max_drawdown: 15.0,
        min_sharpe_ratio: 1.2,
        max_leverage: 1.5,
        min_trades: 10,
    };

    let optimizer = ParameterOptimizer::new(50, 20, starting_capital, constraints);
    let results = optimizer.optimize(data)?;

    if let Some(best) = results.first() {
        Ok(RiskProfile::from_optimization(ProfileType::Moderate, best))
    } else {
        warn!("Moderate optimization found no results, using defaults");
        Ok(RiskProfile::default_moderate())
    }
}

fn optimize_aggressive(data: &[HistoricalDataPoint], starting_capital: f64) -> Result<RiskProfile> {
    let constraints = OptimizationConstraints {
        target_max_drawdown: 25.0,
        min_sharpe_ratio: 1.0,
        max_leverage: 2.5,
        min_trades: 10,
    };

    let optimizer = ParameterOptimizer::new(50, 20, starting_capital, constraints);
    let results = optimizer.optimize(data)?;

    if let Some(best) = results.first() {
        Ok(RiskProfile::from_optimization(ProfileType::Aggressive, best))
    } else {
        warn!("Aggressive optimization found no results, using defaults");
        Ok(RiskProfile::default_aggressive())
    }
}

/// Load a profile from file
pub async fn load_profile(profile_type: ProfileType, profiles_dir: &str) -> Result<RiskProfile> {
    let path = format!("{}/{}.yaml", profiles_dir, profile_type.as_str());

    if Path::new(&path).exists() {
        let content = fs::read_to_string(&path).await?;
        let profile: RiskProfile = serde_yaml::from_str(&content)?;
        info!("Loaded {} profile from {}", profile_type, path);
        Ok(profile)
    } else {
        info!("Profile file not found, using defaults for {}", profile_type);
        Ok(match profile_type {
            ProfileType::Conservative => RiskProfile::default_conservative(),
            ProfileType::Moderate => RiskProfile::default_moderate(),
            ProfileType::Aggressive => RiskProfile::default_aggressive(),
        })
    }
}

/// Save a profile to file
pub async fn save_profile(profile: &RiskProfile, profiles_dir: &str) -> Result<()> {
    // Ensure directory exists
    fs::create_dir_all(profiles_dir).await.ok();

    let path = format!("{}/{}.yaml", profiles_dir, profile.profile_type.as_str());
    let content = serde_yaml::to_string(profile)?;
    fs::write(&path, content).await?;
    info!("Saved {} profile to {}", profile.profile_type, path);
    Ok(())
}

/// Load all profiles
pub async fn load_all_profiles(profiles_dir: &str) -> Result<(RiskProfile, RiskProfile, RiskProfile)> {
    let conservative = load_profile(ProfileType::Conservative, profiles_dir).await?;
    let moderate = load_profile(ProfileType::Moderate, profiles_dir).await?;
    let aggressive = load_profile(ProfileType::Aggressive, profiles_dir).await?;
    Ok((conservative, moderate, aggressive))
}

/// Save all profiles
pub async fn save_all_profiles(
    conservative: &RiskProfile,
    moderate: &RiskProfile,
    aggressive: &RiskProfile,
    profiles_dir: &str,
) -> Result<()> {
    save_profile(conservative, profiles_dir).await?;
    save_profile(moderate, profiles_dir).await?;
    save_profile(aggressive, profiles_dir).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profile_type_conversion() {
        assert_eq!(ProfileType::Conservative.as_str(), "conservative");
        assert_eq!(ProfileType::from_str("moderate"), Some(ProfileType::Moderate));
        assert_eq!(ProfileType::from_str("invalid"), None);
    }

    #[test]
    fn test_default_profiles() {
        let conservative = RiskProfile::default_conservative();
        assert_eq!(conservative.params.leverage_cap, 1.0);

        let moderate = RiskProfile::default_moderate();
        assert_eq!(moderate.params.leverage_cap, 1.5);

        let aggressive = RiskProfile::default_aggressive();
        assert_eq!(aggressive.params.leverage_cap, 2.5);
    }
}
