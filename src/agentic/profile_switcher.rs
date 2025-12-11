//! Profile Switcher (DISABLED FOR LIVE TRADING)
//!
//! Profile switching is DISABLED for live trading.
//! Profiles are used for BACKTESTING ANALYSIS ONLY.
//!
//! Live parameter control is handled by:
//! - Self-Optimizer (genetic algorithm tuning)
//! - Threshold Adjuster (autonomous threshold optimization)
//! - Adaptive Sizer (Kelly criterion sizing)
//!
//! These agentic features operate within bounds defined in bounds.rs
//!
//! To enable profile switching (NOT RECOMMENDED for live):
//! ProfileSwitcher::set_enabled(true)

use std::sync::Arc;
use chrono::{DateTime, Utc, Duration};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::backtest::profiles::{RiskProfile, ProfileType, load_all_profiles};

/// Reason for a profile switch
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SwitchReason {
    HighDrawdown(f64),
    LowWinRate(f64),
    ConsecutiveLosses(u32),
    LowFundingApr(f64),
    RecoveryFromDrawdown,
    ImprovedWinRate(f64),
    ProfitBufferReached(f64),
    ExcellentPerformance,
    ManualOverride,
    BotRestart,
}

impl std::fmt::Display for SwitchReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwitchReason::HighDrawdown(dd) => write!(f, "drawdown {:.1}% exceeds threshold", dd),
            SwitchReason::LowWinRate(wr) => write!(f, "win rate {:.1}% below threshold", wr),
            SwitchReason::ConsecutiveLosses(n) => write!(f, "{} consecutive losses", n),
            SwitchReason::LowFundingApr(apr) => write!(f, "funding APR {:.1}% below threshold", apr),
            SwitchReason::RecoveryFromDrawdown => write!(f, "recovered from drawdown"),
            SwitchReason::ImprovedWinRate(wr) => write!(f, "win rate improved to {:.1}%", wr),
            SwitchReason::ProfitBufferReached(pct) => write!(f, "profit buffer reached {:.1}% of capital", pct),
            SwitchReason::ExcellentPerformance => write!(f, "excellent performance metrics achieved"),
            SwitchReason::ManualOverride => write!(f, "manual override"),
            SwitchReason::BotRestart => write!(f, "bot restart (defaulting to conservative)"),
        }
    }
}

/// Profile switch event record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSwitchEvent {
    pub timestamp: DateTime<Utc>,
    pub from_profile: ProfileType,
    pub to_profile: ProfileType,
    pub reason: SwitchReason,
}

/// Current performance metrics for switch decisions
#[derive(Debug, Clone, Default)]
pub struct CurrentMetrics {
    pub drawdown_pct: f64,
    pub win_rate_pct: f64,
    pub consecutive_losses: u32,
    pub funding_apr: f64,
    pub profit_buffer_pct: f64,
    pub completed_trades: u32,
}

/// Profile switcher state
#[derive(Debug)]
struct SwitcherState {
    current_profile: ProfileType,
    last_switch: Option<DateTime<Utc>>,
    switch_history: Vec<ProfileSwitchEvent>,
    manual_override: bool,
    leverage_enabled: bool,
}

/// Profile switcher (DISABLED by default for live trading)
pub struct ProfileSwitcher {
    state: Arc<RwLock<SwitcherState>>,
    profiles_dir: String,
    conservative: Arc<RwLock<RiskProfile>>,
    moderate: Arc<RwLock<RiskProfile>>,
    aggressive: Arc<RwLock<RiskProfile>>,
    enabled: Arc<RwLock<bool>>,  // DISABLED by default
    cooldown_hours: i64,
}

impl ProfileSwitcher {
    /// Create a new profile switcher (DISABLED by default)
    pub async fn new(profiles_dir: &str, leverage_enabled: bool) -> Self {
        let (conservative, moderate, aggressive) = load_all_profiles(profiles_dir)
            .await
            .unwrap_or_else(|_| (
                RiskProfile::default_conservative(),
                RiskProfile::default_moderate(),
                RiskProfile::default_aggressive(),
            ));

        // NOTE: Profile switching is DISABLED by default
        // Agentic optimization (self-optimizer, threshold adjuster, adaptive sizer) controls live params
        info!("ProfileSwitcher initialized - DISABLED for live trading");
        info!("Agentic optimization active within bounds");

        Self {
            state: Arc::new(RwLock::new(SwitcherState {
                current_profile: ProfileType::Conservative,
                last_switch: None,
                switch_history: Vec::new(),
                manual_override: false,
                leverage_enabled,
            })),
            profiles_dir: profiles_dir.to_string(),
            conservative: Arc::new(RwLock::new(conservative)),
            moderate: Arc::new(RwLock::new(moderate)),
            aggressive: Arc::new(RwLock::new(aggressive)),
            enabled: Arc::new(RwLock::new(false)),  // DISABLED by default
            cooldown_hours: 24,
        }
    }

    /// Check if profile switching is enabled
    pub fn is_enabled(&self) -> bool {
        *self.enabled.read()
    }

    /// Enable or disable profile switching (NOT RECOMMENDED for live trading)
    pub fn set_enabled(&self, enabled: bool) {
        *self.enabled.write() = enabled;
        if enabled {
            warn!("Profile switching ENABLED - NOT RECOMMENDED for live trading");
        } else {
            info!("Profile switching DISABLED - agentic optimization active");
        }
    }

    /// Get current profile type
    pub fn get_current_profile_type(&self) -> ProfileType {
        self.state.read().current_profile
    }

    /// Get current active profile
    pub fn get_current_profile(&self) -> RiskProfile {
        let state = self.state.read();
        match state.current_profile {
            ProfileType::Conservative => self.conservative.read().clone(),
            ProfileType::Moderate => self.moderate.read().clone(),
            ProfileType::Aggressive => self.aggressive.read().clone(),
        }
    }

    /// Get all profiles (for backtesting analysis)
    pub fn get_all_profiles(&self) -> (RiskProfile, RiskProfile, RiskProfile) {
        (
            self.conservative.read().clone(),
            self.moderate.read().clone(),
            self.aggressive.read().clone(),
        )
    }

    /// Get switch history
    pub fn get_switch_history(&self) -> Vec<ProfileSwitchEvent> {
        self.state.read().switch_history.clone()
    }

    /// Evaluate and potentially switch profiles (only if enabled)
    pub fn evaluate_and_switch(&self, _metrics: &CurrentMetrics) -> Option<ProfileSwitchEvent> {
        // Profile switching is DISABLED by default
        if !self.is_enabled() {
            return None;
        }

        // Check cooldown
        let state = self.state.read();
        if state.manual_override {
            return None;
        }

        if let Some(last) = state.last_switch {
            let elapsed = Utc::now() - last;
            if elapsed < Duration::hours(self.cooldown_hours) {
                return None;
            }
        }

        // Profile switching logic would go here if enabled
        // For now, always returns None since disabled
        None
    }
}
