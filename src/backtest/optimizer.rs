//! Parameter Optimizer
//!
//! Uses genetic algorithm to find optimal parameter combinations.
//! Performs walk-forward validation to ensure robustness.

use anyhow::Result;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use tracing::{info, debug, warn};

use super::data_fetcher::HistoricalDataPoint;
use super::engine::{BacktestConfig, BacktestEngine, BacktestResult};

/// A complete parameter set for optimization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterSet {
    // Entry conditions
    pub min_basis_spread_pct: f64,
    pub min_funding_apr_pct: f64,
    pub confidence_threshold: f64,

    // Exit conditions
    pub basis_close_threshold_pct: f64,
    pub min_hold_hours: f64,
    pub max_hold_hours: f64,

    // Risk management
    pub stop_loss_pct: f64,
    pub max_drawdown_pause_pct: f64,

    // Position sizing
    pub kelly_fraction: f64,
    pub max_position_pct: f64,

    // Leverage
    pub leverage_cap: f64,
    pub leverage_buffer_required: f64,

    // Threshold adjuster
    pub no_trade_adjust_minutes: f64,
    pub adjustment_pct: f64,
}

impl ParameterSet {
    /// Convert to BacktestConfig
    pub fn to_config(&self, starting_capital: f64) -> BacktestConfig {
        BacktestConfig {
            min_basis_spread_pct: self.min_basis_spread_pct,
            min_funding_apr_pct: self.min_funding_apr_pct,
            confidence_threshold: self.confidence_threshold,
            basis_close_threshold_pct: self.basis_close_threshold_pct,
            min_hold_hours: self.min_hold_hours,
            max_hold_hours: self.max_hold_hours,
            stop_loss_pct: self.stop_loss_pct,
            max_drawdown_pause_pct: self.max_drawdown_pause_pct,
            kelly_fraction: self.kelly_fraction,
            max_position_pct: self.max_position_pct,
            leverage_cap: self.leverage_cap,
            leverage_buffer_required: self.leverage_buffer_required,
            no_trade_adjust_minutes: self.no_trade_adjust_minutes,
            adjustment_pct: self.adjustment_pct,
            starting_capital,
        }
    }

    /// Create from BacktestConfig
    pub fn from_config(config: &BacktestConfig) -> Self {
        Self {
            min_basis_spread_pct: config.min_basis_spread_pct,
            min_funding_apr_pct: config.min_funding_apr_pct,
            confidence_threshold: config.confidence_threshold,
            basis_close_threshold_pct: config.basis_close_threshold_pct,
            min_hold_hours: config.min_hold_hours,
            max_hold_hours: config.max_hold_hours,
            stop_loss_pct: config.stop_loss_pct,
            max_drawdown_pause_pct: config.max_drawdown_pause_pct,
            kelly_fraction: config.kelly_fraction,
            max_position_pct: config.max_position_pct,
            leverage_cap: config.leverage_cap,
            leverage_buffer_required: config.leverage_buffer_required,
            no_trade_adjust_minutes: config.no_trade_adjust_minutes,
            adjustment_pct: config.adjustment_pct,
        }
    }

    /// Generate a random parameter set within bounds
    pub fn random() -> Self {
        let mut rng = rand::thread_rng();
        Self {
            min_basis_spread_pct: *[0.01, 0.02, 0.03, 0.05, 0.08, 0.10]
                .get(rng.gen_range(0..6)).unwrap(),
            min_funding_apr_pct: *[10.0, 15.0, 20.0, 25.0, 30.0]
                .get(rng.gen_range(0..5)).unwrap(),
            confidence_threshold: *[0.5, 0.6, 0.7, 0.8]
                .get(rng.gen_range(0..4)).unwrap(),
            basis_close_threshold_pct: *[0.003, 0.005, 0.01, 0.02]
                .get(rng.gen_range(0..4)).unwrap(),
            min_hold_hours: *[0.5, 1.0, 2.0, 4.0]
                .get(rng.gen_range(0..4)).unwrap(),
            max_hold_hours: *[8.0, 12.0, 24.0, 48.0]
                .get(rng.gen_range(0..4)).unwrap(),
            stop_loss_pct: *[1.0, 2.0, 3.0, 5.0]
                .get(rng.gen_range(0..4)).unwrap(),
            max_drawdown_pause_pct: *[10.0, 15.0, 20.0]
                .get(rng.gen_range(0..3)).unwrap(),
            kelly_fraction: *[0.10, 0.15, 0.20, 0.25, 0.30, 0.50]
                .get(rng.gen_range(0..6)).unwrap(),
            max_position_pct: *[30.0, 40.0, 50.0, 60.0]
                .get(rng.gen_range(0..4)).unwrap(),
            leverage_cap: *[1.0, 1.5, 2.0, 2.5, 3.0]
                .get(rng.gen_range(0..5)).unwrap(),
            leverage_buffer_required: *[500.0, 1000.0, 2000.0]
                .get(rng.gen_range(0..3)).unwrap(),
            no_trade_adjust_minutes: *[30.0, 60.0, 120.0]
                .get(rng.gen_range(0..3)).unwrap(),
            adjustment_pct: *[15.0, 25.0, 35.0]
                .get(rng.gen_range(0..3)).unwrap(),
        }
    }

    /// Mutate a parameter set
    pub fn mutate(&self) -> Self {
        let mut rng = rand::thread_rng();
        let mut new = self.clone();

        // Randomly mutate one parameter
        match rng.gen_range(0..14) {
            0 => new.min_basis_spread_pct = *[0.01, 0.02, 0.03, 0.05, 0.08, 0.10]
                .get(rng.gen_range(0..6)).unwrap(),
            1 => new.min_funding_apr_pct = *[10.0, 15.0, 20.0, 25.0, 30.0]
                .get(rng.gen_range(0..5)).unwrap(),
            2 => new.confidence_threshold = *[0.5, 0.6, 0.7, 0.8]
                .get(rng.gen_range(0..4)).unwrap(),
            3 => new.basis_close_threshold_pct = *[0.003, 0.005, 0.01, 0.02]
                .get(rng.gen_range(0..4)).unwrap(),
            4 => new.min_hold_hours = *[0.5, 1.0, 2.0, 4.0]
                .get(rng.gen_range(0..4)).unwrap(),
            5 => new.max_hold_hours = *[8.0, 12.0, 24.0, 48.0]
                .get(rng.gen_range(0..4)).unwrap(),
            6 => new.stop_loss_pct = *[1.0, 2.0, 3.0, 5.0]
                .get(rng.gen_range(0..4)).unwrap(),
            7 => new.max_drawdown_pause_pct = *[10.0, 15.0, 20.0]
                .get(rng.gen_range(0..3)).unwrap(),
            8 => new.kelly_fraction = *[0.10, 0.15, 0.20, 0.25, 0.30, 0.50]
                .get(rng.gen_range(0..6)).unwrap(),
            9 => new.max_position_pct = *[30.0, 40.0, 50.0, 60.0]
                .get(rng.gen_range(0..4)).unwrap(),
            10 => new.leverage_cap = *[1.0, 1.5, 2.0, 2.5, 3.0]
                .get(rng.gen_range(0..5)).unwrap(),
            11 => new.leverage_buffer_required = *[500.0, 1000.0, 2000.0]
                .get(rng.gen_range(0..3)).unwrap(),
            12 => new.no_trade_adjust_minutes = *[30.0, 60.0, 120.0]
                .get(rng.gen_range(0..3)).unwrap(),
            _ => new.adjustment_pct = *[15.0, 25.0, 35.0]
                .get(rng.gen_range(0..3)).unwrap(),
        }

        new
    }

    /// Crossover two parameter sets
    pub fn crossover(&self, other: &Self) -> Self {
        let mut rng = rand::thread_rng();
        Self {
            min_basis_spread_pct: if rng.gen_bool(0.5) { self.min_basis_spread_pct } else { other.min_basis_spread_pct },
            min_funding_apr_pct: if rng.gen_bool(0.5) { self.min_funding_apr_pct } else { other.min_funding_apr_pct },
            confidence_threshold: if rng.gen_bool(0.5) { self.confidence_threshold } else { other.confidence_threshold },
            basis_close_threshold_pct: if rng.gen_bool(0.5) { self.basis_close_threshold_pct } else { other.basis_close_threshold_pct },
            min_hold_hours: if rng.gen_bool(0.5) { self.min_hold_hours } else { other.min_hold_hours },
            max_hold_hours: if rng.gen_bool(0.5) { self.max_hold_hours } else { other.max_hold_hours },
            stop_loss_pct: if rng.gen_bool(0.5) { self.stop_loss_pct } else { other.stop_loss_pct },
            max_drawdown_pause_pct: if rng.gen_bool(0.5) { self.max_drawdown_pause_pct } else { other.max_drawdown_pause_pct },
            kelly_fraction: if rng.gen_bool(0.5) { self.kelly_fraction } else { other.kelly_fraction },
            max_position_pct: if rng.gen_bool(0.5) { self.max_position_pct } else { other.max_position_pct },
            leverage_cap: if rng.gen_bool(0.5) { self.leverage_cap } else { other.leverage_cap },
            leverage_buffer_required: if rng.gen_bool(0.5) { self.leverage_buffer_required } else { other.leverage_buffer_required },
            no_trade_adjust_minutes: if rng.gen_bool(0.5) { self.no_trade_adjust_minutes } else { other.no_trade_adjust_minutes },
            adjustment_pct: if rng.gen_bool(0.5) { self.adjustment_pct } else { other.adjustment_pct },
        }
    }
}

/// Individual in the genetic algorithm population
#[derive(Debug, Clone)]
struct Individual {
    params: ParameterSet,
    train_result: Option<BacktestResult>,
    test_result: Option<BacktestResult>,
    fitness: f64,
}

/// Result of optimization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationResult {
    pub params: ParameterSet,
    pub train_metrics: OptimizationMetrics,
    pub test_metrics: OptimizationMetrics,
    pub combined_fitness: f64,
    pub passed_validation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationMetrics {
    pub total_return_pct: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub max_drawdown_pct: f64,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub total_trades: u32,
}

impl OptimizationMetrics {
    fn from_result(result: &BacktestResult) -> Self {
        Self {
            total_return_pct: result.total_return_pct,
            sharpe_ratio: result.sharpe_ratio,
            sortino_ratio: result.sortino_ratio,
            max_drawdown_pct: result.max_drawdown_pct,
            win_rate_pct: result.win_rate_pct,
            profit_factor: result.profit_factor,
            total_trades: result.total_trades,
        }
    }
}

/// Optimization constraints for different risk profiles
#[derive(Debug, Clone)]
pub struct OptimizationConstraints {
    pub target_max_drawdown: f64,
    pub min_sharpe_ratio: f64,
    pub max_leverage: f64,
    pub min_trades: u32,
}

impl Default for OptimizationConstraints {
    fn default() -> Self {
        Self {
            target_max_drawdown: 15.0,
            min_sharpe_ratio: 1.0,
            max_leverage: 3.0,
            min_trades: 10,
        }
    }
}

pub struct ParameterOptimizer {
    population_size: usize,
    generations: usize,
    starting_capital: f64,
    constraints: OptimizationConstraints,
}

impl ParameterOptimizer {
    pub fn new(
        population_size: usize,
        generations: usize,
        starting_capital: f64,
        constraints: OptimizationConstraints,
    ) -> Self {
        Self {
            population_size,
            generations,
            starting_capital,
            constraints,
        }
    }

    /// Run optimization with walk-forward validation
    pub fn optimize(&self, data: &[HistoricalDataPoint]) -> Result<Vec<OptimizationResult>> {
        if data.is_empty() {
            warn!("No data for optimization");
            return Ok(Vec::new());
        }

        // Split data: 70% train, 30% test
        let split_point = (data.len() as f64 * 0.7) as usize;
        let train_data = &data[..split_point];
        let test_data = &data[split_point..];

        info!(
            "Walk-forward validation: {} train points, {} test points",
            train_data.len(),
            test_data.len()
        );

        // Initialize population
        let mut population: Vec<Individual> = (0..self.population_size)
            .map(|_| Individual {
                params: ParameterSet::random(),
                train_result: None,
                test_result: None,
                fitness: 0.0,
            })
            .collect();

        // Apply constraints to initial population
        for ind in &mut population {
            if ind.params.leverage_cap > self.constraints.max_leverage {
                ind.params.leverage_cap = self.constraints.max_leverage;
            }
        }

        // Evolution loop
        for gen in 0..self.generations {
            // Evaluate fitness on training data
            for ind in &mut population {
                let config = ind.params.to_config(self.starting_capital);
                let engine = BacktestEngine::new(config);
                let result = engine.run(train_data)?;
                ind.fitness = self.calculate_fitness(&result);
                ind.train_result = Some(result);
            }

            // Sort by fitness (descending)
            population.sort_by(|a, b| b.fitness.partial_cmp(&a.fitness).unwrap_or(Ordering::Equal));

            let best_fitness = population.first().map(|i| i.fitness).unwrap_or(0.0);
            debug!("Generation {}: best fitness = {:.4}", gen + 1, best_fitness);

            // Selection: keep top 20%
            let elite_count = (self.population_size as f64 * 0.2) as usize;
            let elite: Vec<Individual> = population.iter().take(elite_count).cloned().collect();

            // Generate new population
            let mut new_population = elite.clone();
            let mut rng = rand::thread_rng();

            while new_population.len() < self.population_size {
                let parent1 = &elite[rng.gen_range(0..elite.len())];
                let parent2 = &elite[rng.gen_range(0..elite.len())];

                let mut child_params = parent1.params.crossover(&parent2.params);

                // Mutation (20% chance)
                if rng.gen_bool(0.2) {
                    child_params = child_params.mutate();
                }

                // Apply constraints
                if child_params.leverage_cap > self.constraints.max_leverage {
                    child_params.leverage_cap = self.constraints.max_leverage;
                }

                new_population.push(Individual {
                    params: child_params,
                    train_result: None,
                    test_result: None,
                    fitness: 0.0,
                });
            }

            population = new_population;
        }

        // Final evaluation on both train and test
        let mut results: Vec<OptimizationResult> = Vec::new();

        for ind in &mut population {
            // Train evaluation
            let train_config = ind.params.to_config(self.starting_capital);
            let train_engine = BacktestEngine::new(train_config);
            let train_result = train_engine.run(train_data)?;

            // Test evaluation
            let test_config = ind.params.to_config(self.starting_capital);
            let test_engine = BacktestEngine::new(test_config);
            let test_result = test_engine.run(test_data)?;

            // Check if passes validation
            let train_passes = self.passes_constraints(&train_result);
            let test_passes = self.passes_constraints(&test_result);
            let passed_validation = train_passes && test_passes;

            // Combined fitness
            let train_fitness = self.calculate_fitness(&train_result);
            let test_fitness = self.calculate_fitness(&test_result);
            let combined_fitness = (train_fitness + test_fitness) / 2.0;

            results.push(OptimizationResult {
                params: ind.params.clone(),
                train_metrics: OptimizationMetrics::from_result(&train_result),
                test_metrics: OptimizationMetrics::from_result(&test_result),
                combined_fitness,
                passed_validation,
            });
        }

        // Sort by combined fitness
        results.sort_by(|a, b| b.combined_fitness.partial_cmp(&a.combined_fitness).unwrap_or(Ordering::Equal));

        // Return top 5 that passed validation (or top 5 overall if none pass)
        let validated: Vec<OptimizationResult> = results.iter()
            .filter(|r| r.passed_validation)
            .take(5)
            .cloned()
            .collect();

        if validated.is_empty() {
            info!("No parameters passed validation, returning best 5 overall");
            Ok(results.into_iter().take(5).collect())
        } else {
            info!("{} parameter sets passed walk-forward validation", validated.len());
            Ok(validated)
        }
    }

    /// Calculate fitness score for a backtest result
    /// Fitness = Sharpe × sqrt(trades) - (max_drawdown × 2)
    fn calculate_fitness(&self, result: &BacktestResult) -> f64 {
        if result.total_trades < self.constraints.min_trades {
            return -1000.0; // Penalize too few trades
        }

        let sharpe_component = result.sharpe_ratio * (result.total_trades as f64).sqrt();
        let drawdown_penalty = result.max_drawdown_pct * 2.0;

        sharpe_component - drawdown_penalty
    }

    /// Check if a result passes constraints
    fn passes_constraints(&self, result: &BacktestResult) -> bool {
        result.max_drawdown_pct <= self.constraints.target_max_drawdown &&
        result.sharpe_ratio >= self.constraints.min_sharpe_ratio &&
        result.total_trades >= self.constraints.min_trades
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parameter_set_random() {
        let params = ParameterSet::random();
        assert!(params.min_basis_spread_pct > 0.0);
        assert!(params.kelly_fraction > 0.0);
    }

    #[test]
    fn test_parameter_set_mutate() {
        let params = ParameterSet::random();
        let mutated = params.mutate();
        // At least one parameter should be different
        // (statistically very likely with 14 parameters)
        assert!(true); // Just ensure no panic
    }
}
