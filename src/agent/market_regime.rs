//! Market Regime Detection
//!
//! Detects whether the market is in contango (perp > spot) or backwardation (perp < spot)
//! and determines the appropriate position direction for basis trading.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Market regime based on perp vs spot price relationship
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarketRegime {
    /// Perp > Spot: Positive funding, shorts receive
    Contango,
    /// Perp < Spot: Negative funding, longs receive  
    Backwardation,
    /// Prices too close to determine regime
    Neutral,
}

impl fmt::Display for MarketRegime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MarketRegime::Contango => write!(f, "CONTANGO"),
            MarketRegime::Backwardation => write!(f, "BACKWARDATION"),
            MarketRegime::Neutral => write!(f, "NEUTRAL"),
        }
    }
}

/// Position direction for basis trading
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PositionDirection {
    /// Long spot, short perp - profits from positive funding (contango)
    LongSpotShortPerp,
    /// Short spot, long perp - profits from negative funding (backwardation)
    ShortSpotLongPerp,
}

impl fmt::Display for PositionDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PositionDirection::LongSpotShortPerp => write!(f, "LONG_SPOT_SHORT_PERP"),
            PositionDirection::ShortSpotLongPerp => write!(f, "SHORT_SPOT_LONG_PERP"),
        }
    }
}

impl PositionDirection {
    /// Get the correct direction for a market regime
    pub fn for_regime(regime: MarketRegime) -> Option<Self> {
        match regime {
            MarketRegime::Contango => Some(PositionDirection::LongSpotShortPerp),
            MarketRegime::Backwardation => Some(PositionDirection::ShortSpotLongPerp),
            MarketRegime::Neutral => None,
        }
    }
    
    /// Check if direction matches regime (safety check)
    pub fn matches_regime(&self, regime: MarketRegime) -> bool {
        match (self, regime) {
            (PositionDirection::LongSpotShortPerp, MarketRegime::Contango) => true,
            (PositionDirection::ShortSpotLongPerp, MarketRegime::Backwardation) => true,
            _ => false,
        }
    }
}

/// Detect current market regime from prices
pub fn detect_regime(spot_price: f64, perp_price: f64, threshold_pct: f64) -> MarketRegime {
    if spot_price <= 0.0 || perp_price <= 0.0 {
        return MarketRegime::Neutral;
    }
    
    let basis_pct = ((perp_price - spot_price) / spot_price) * 100.0;
    
    if basis_pct > threshold_pct {
        MarketRegime::Contango
    } else if basis_pct < -threshold_pct {
        MarketRegime::Backwardation
    } else {
        MarketRegime::Neutral
    }
}

/// Check if funding direction is favorable for position
pub fn is_funding_favorable(funding_apr: f64, direction: PositionDirection) -> bool {
    match direction {
        // Long spot, short perp: want POSITIVE funding (shorts receive)
        PositionDirection::LongSpotShortPerp => funding_apr > 0.0,
        // Short spot, long perp: want NEGATIVE funding (longs receive)
        PositionDirection::ShortSpotLongPerp => funding_apr < 0.0,
    }
}

/// Get the funding APR threshold for entry based on direction
/// Returns (min_apr, max_apr) where the funding must be within this range
pub fn get_entry_funding_range(direction: PositionDirection, threshold: f64) -> (f64, f64) {
    match direction {
        // For contango: funding must be >= +threshold
        PositionDirection::LongSpotShortPerp => (threshold, f64::MAX),
        // For backwardation: funding must be <= -threshold
        PositionDirection::ShortSpotLongPerp => (f64::MIN, -threshold),
    }
}

/// Get the exit funding threshold based on direction
/// Returns true if funding has become unfavorable
pub fn should_exit_on_funding(
    entry_funding: f64, 
    current_funding: f64, 
    direction: PositionDirection,
    exit_threshold: f64,
) -> bool {
    match direction {
        // Exit long spot/short perp if funding drops below exit_threshold or flips negative
        PositionDirection::LongSpotShortPerp => {
            current_funding < exit_threshold || 
            (entry_funding > 0.0 && current_funding < -5.0)
        },
        // Exit short spot/long perp if funding becomes significantly positive (unfavorable)
        // For backwardation: we entered with negative funding, exit if it flips positive
        PositionDirection::ShortSpotLongPerp => {
            // Exit if funding becomes significantly positive (threshold default 5%)
            current_funding > exit_threshold || 
            // Or if it completely flipped from negative to moderately positive
            (entry_funding < 0.0 && current_funding > exit_threshold / 2.0)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_regime_contango() {
        let regime = detect_regime(100.0, 100.1, 0.05);
        assert_eq!(regime, MarketRegime::Contango);
    }

    #[test]
    fn test_detect_regime_backwardation() {
        let regime = detect_regime(100.0, 99.9, 0.05);
        assert_eq!(regime, MarketRegime::Backwardation);
    }

    #[test]
    fn test_detect_regime_neutral() {
        let regime = detect_regime(100.0, 100.01, 0.05);
        assert_eq!(regime, MarketRegime::Neutral);
    }

    #[test]
    fn test_direction_for_regime() {
        assert_eq!(
            PositionDirection::for_regime(MarketRegime::Contango),
            Some(PositionDirection::LongSpotShortPerp)
        );
        assert_eq!(
            PositionDirection::for_regime(MarketRegime::Backwardation),
            Some(PositionDirection::ShortSpotLongPerp)
        );
        assert_eq!(
            PositionDirection::for_regime(MarketRegime::Neutral),
            None
        );
    }

    #[test]
    fn test_is_funding_favorable() {
        // Contango: positive funding is favorable
        assert!(is_funding_favorable(15.0, PositionDirection::LongSpotShortPerp));
        assert!(!is_funding_favorable(-15.0, PositionDirection::LongSpotShortPerp));
        
        // Backwardation: negative funding is favorable
        assert!(is_funding_favorable(-15.0, PositionDirection::ShortSpotLongPerp));
        assert!(!is_funding_favorable(15.0, PositionDirection::ShortSpotLongPerp));
    }
}
