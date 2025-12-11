//! Self-Optimizer Module
//!
//! Genetic algorithm-based parameter optimization that runs every 24 hours.
//! Automatically tunes trading parameters based on historical performance,
//! with changes limited to 20% per optimization cycle.
//!
//! IMPORTANT: Uses AgenticBounds from bounds.rs as SINGLE SOURCE OF TRUTH

use std::sync::Arc;
use tokio::sync::RwLock;
use rand::prelude::*;
use rand::rngs::StdRng;
use rand::SeedableRng;
use serde::{Deserialize, Serialize};
use tracing::{info, debug};
use chrono::{Utc, DateTime};

use crate::agentic::performance_db::{PerformanceDb, TradeOutcome};
use crate::agentic::bounds::AgenticBounds;

/// Optimizable trading parameters
/// All bounds come from AgenticBounds (SINGLE SOURCE OF TRUTH)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradingParameters {
    /// Minimum basis spread percentage to enter
    pub min_basis_pct: f64,
    /// Minimum funding APR to enter
    pub min_funding_apr: f64,
    /// Maximum hours to hold position
    pub max_hold_hours: f64,
    /// Confidence threshold for entry
    pub confidence_threshold: f64,
    /// Kelly criterion multiplier
    pub kelly_multiplier: f64,
}

impl Default for TradingParameters {
    fn default() -> Self {
        let bounds = AgenticBounds::default();
        Self {
            min_basis_pct: 0.08,  // Middle of range
            min_funding_apr: 15.0,
            max_hold_hours: 24.0,
            confidence_threshold: 0.70,
            kelly_multiplier: bounds.kelly.default,
        }
    }
}

impl TradingParameters {
    /// Convert parameters to chromosome (normalized 0.0-1.0 range)
    /// Uses AgenticBounds as SINGLE SOURCE OF TRUTH
    pub fn to_chromosome(&self, bounds: &AgenticBounds) -> Chromosome {
        Chromosome {
            genes: vec![
                bounds.normalize(self.min_basis_pct, bounds.basis_bounds()),
                bounds.normalize(self.min_funding_apr, bounds.funding_bounds()),
                bounds.normalize(self.max_hold_hours, bounds.max_hold_bounds()),
                bounds.normalize(self.confidence_threshold, bounds.confidence_bounds()),
                bounds.normalize(self.kelly_multiplier, bounds.kelly_bounds()),
            ],
        }
    }

    /// Create parameters from chromosome (denormalize from 0.0-1.0)
    /// Uses AgenticBounds as SINGLE SOURCE OF TRUTH
    pub fn from_chromosome(chromosome: &Chromosome, bounds: &AgenticBounds) -> Self {
        Self {
            min_basis_pct: bounds.denormalize(chromosome.genes[0], bounds.basis_bounds()),
            min_funding_apr: bounds.denormalize(chromosome.genes[1], bounds.funding_bounds()),
            max_hold_hours: bounds.denormalize(chromosome.genes[2], bounds.max_hold_bounds()),
            confidence_threshold: bounds.denormalize(chromosome.genes[3], bounds.confidence_bounds()),
            kelly_multiplier: bounds.denormalize(chromosome.genes[4], bounds.kelly_bounds()),
        }
    }

    /// Apply bounds clamping with logging
    /// Uses AgenticBounds as SINGLE SOURCE OF TRUTH
    pub fn clamp_to_bounds(&self, bounds: &AgenticBounds) -> Self {
        Self {
            min_basis_pct: bounds.clamp_basis_threshold(self.min_basis_pct),
            min_funding_apr: bounds.clamp_funding_threshold(self.min_funding_apr),
            max_hold_hours: bounds.clamp_max_hold_hours(self.max_hold_hours),
            confidence_threshold: bounds.clamp_confidence(self.confidence_threshold),
            kelly_multiplier: bounds.clamp_kelly(self.kelly_multiplier),
        }
    }

    pub fn limit_changes(&self, new_params: &TradingParameters, max_change_pct: f64, bounds: &AgenticBounds) -> TradingParameters {
        let limited = TradingParameters {
            min_basis_pct: limit_change(self.min_basis_pct, new_params.min_basis_pct, max_change_pct),
            min_funding_apr: limit_change(self.min_funding_apr, new_params.min_funding_apr, max_change_pct),
            max_hold_hours: limit_change(self.max_hold_hours, new_params.max_hold_hours, max_change_pct),
            confidence_threshold: limit_change(self.confidence_threshold, new_params.confidence_threshold, max_change_pct),
            kelly_multiplier: limit_change(self.kelly_multiplier, new_params.kelly_multiplier, max_change_pct),
        };
        // Always clamp final result to bounds
        limited.clamp_to_bounds(bounds)
    }
}

#[derive(Debug, Clone)]
pub struct Chromosome {
    pub genes: Vec<f64>,
}

impl Chromosome {
    pub fn random(rng: &mut StdRng) -> Self {
        Self {
            genes: (0..5).map(|_| rng.gen::<f64>()).collect(),
        }
    }

    pub fn crossover(&self, other: &Chromosome, rng: &mut StdRng) -> (Chromosome, Chromosome) {
        let crossover_point = rng.gen_range(1..self.genes.len());

        let mut child1_genes = self.genes[..crossover_point].to_vec();
        child1_genes.extend_from_slice(&other.genes[crossover_point..]);

        let mut child2_genes = other.genes[..crossover_point].to_vec();
        child2_genes.extend_from_slice(&self.genes[crossover_point..]);

        (
            Chromosome { genes: child1_genes },
            Chromosome { genes: child2_genes },
        )
    }

    pub fn mutate(&mut self, mutation_rate: f64, rng: &mut StdRng) {
        for gene in &mut self.genes {
            if rng.gen::<f64>() < mutation_rate {
                let delta = rng.gen::<f64>() * 0.2 - 0.1;
                *gene = (*gene + delta).clamp(0.0, 1.0);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Individual {
    pub chromosome: Chromosome,
    pub fitness: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizationResult {
    pub timestamp: DateTime<Utc>,
    pub old_params: TradingParameters,
    pub new_params: TradingParameters,
    pub fitness_improvement: f64,
    pub generations_run: usize,
    pub trades_analyzed: usize,
}

pub struct SelfOptimizer {
    performance_db: Arc<PerformanceDb>,
    current_params: Arc<RwLock<TradingParameters>>,
    last_optimization: Arc<RwLock<Option<DateTime<Utc>>>>,
    history: Arc<RwLock<Vec<OptimizationResult>>>,
    bounds: AgenticBounds,  // SINGLE SOURCE OF TRUTH
    population_size: usize,
    generations: usize,
    mutation_rate: f64,
    elite_count: usize,
    max_change_pct: f64,
    optimization_interval_hours: u64,
}

impl SelfOptimizer {
    pub fn new(performance_db: Arc<PerformanceDb>) -> Self {
        let bounds = AgenticBounds::default();
        info!("SelfOptimizer using AgenticBounds (SINGLE SOURCE OF TRUTH)");

        Self {
            performance_db,
            current_params: Arc::new(RwLock::new(TradingParameters::default())),
            last_optimization: Arc::new(RwLock::new(None)),
            history: Arc::new(RwLock::new(Vec::new())),
            bounds,
            population_size: 50,
            generations: 100,
            mutation_rate: 0.1,
            elite_count: 5,
            max_change_pct: 0.20,
            optimization_interval_hours: 24,
        }
    }

    pub async fn get_params(&self) -> TradingParameters {
        self.current_params.read().await.clone()
    }

    pub async fn set_params(&self, params: TradingParameters) {
        // Always clamp to bounds before storing
        let clamped = params.clamp_to_bounds(&self.bounds);
        *self.current_params.write().await = clamped;
    }

    pub async fn should_optimize(&self) -> bool {
        let last = self.last_optimization.read().await;
        match *last {
            None => true,
            Some(last_time) => {
                let hours_since = (Utc::now() - last_time).num_hours();
                hours_since >= self.optimization_interval_hours as i64
            }
        }
    }

    pub async fn optimize(&self) -> Option<OptimizationResult> {
        let trades = self.performance_db.get_recent_trades(500).await;

        if trades.len() < 20 {
            info!("Insufficient trades for optimization: {} need 20+", trades.len());
            return None;
        }

        info!("Starting genetic algorithm optimization with {} trades", trades.len());
        info!("Using AgenticBounds: Kelly {:.0}%-{:.0}%, Funding {:.0}%-{:.0}%",
            self.bounds.kelly.min * 100.0, self.bounds.kelly.max * 100.0,
            self.bounds.entry.min_funding_apr_pct.0, self.bounds.entry.min_funding_apr_pct.1);

        let old_params = self.current_params.read().await.clone();

        // Use StdRng which is Send
        let mut rng = StdRng::from_entropy();

        let mut population = self.initialize_population(&old_params, &mut rng);

        for individual in &mut population {
            individual.fitness = self.evaluate_fitness(&individual.chromosome, &trades);
        }

        for gen in 0..self.generations {
            population.sort_by(|a, b| b.fitness.partial_cmp(&a.fitness).unwrap());

            if gen % 20 == 0 {
                debug!(
                    "Generation {}: best fitness = {:.4}",
                    gen, population[0].fitness
                );
            }

            let mut next_gen = Vec::new();

            for i in 0..self.elite_count {
                next_gen.push(population[i].clone());
            }

            while next_gen.len() < self.population_size {
                let parent1 = self.tournament_select(&population, &mut rng);
                let parent2 = self.tournament_select(&population, &mut rng);

                let (mut child1, mut child2) = parent1.chromosome.crossover(&parent2.chromosome, &mut rng);

                child1.mutate(self.mutation_rate, &mut rng);
                child2.mutate(self.mutation_rate, &mut rng);

                let fitness1 = self.evaluate_fitness(&child1, &trades);
                let fitness2 = self.evaluate_fitness(&child2, &trades);

                next_gen.push(Individual { chromosome: child1, fitness: fitness1 });
                if next_gen.len() < self.population_size {
                    next_gen.push(Individual { chromosome: child2, fitness: fitness2 });
                }
            }

            population = next_gen;
        }

        population.sort_by(|a, b| b.fitness.partial_cmp(&a.fitness).unwrap());
        let best = &population[0];

        // Convert chromosome to params and apply bounds
        let optimized_params = TradingParameters::from_chromosome(&best.chromosome, &self.bounds);
        let new_params = old_params.limit_changes(&optimized_params, self.max_change_pct, &self.bounds);

        let old_fitness = self.evaluate_fitness(&old_params.to_chromosome(&self.bounds), &trades);
        let fitness_improvement = best.fitness - old_fitness;

        info!(
            "Optimization complete: fitness {:.4} -> {:.4} ({:+.2}%)",
            old_fitness, best.fitness, fitness_improvement * 100.0
        );

        info!(
            "Parameter changes: basis {:.2}%->{:.2}%, funding {:.1}->{:.1}, hold {:.0}h->{:.0}h, kelly {:.0}%->{:.0}%",
            old_params.min_basis_pct * 100.0, new_params.min_basis_pct * 100.0,
            old_params.min_funding_apr, new_params.min_funding_apr,
            old_params.max_hold_hours, new_params.max_hold_hours,
            old_params.kelly_multiplier * 100.0, new_params.kelly_multiplier * 100.0
        );

        *self.current_params.write().await = new_params.clone();
        *self.last_optimization.write().await = Some(Utc::now());

        let result = OptimizationResult {
            timestamp: Utc::now(),
            old_params,
            new_params,
            fitness_improvement,
            generations_run: self.generations,
            trades_analyzed: trades.len(),
        };

        self.history.write().await.push(result.clone());

        Some(result)
    }

    fn initialize_population(&self, current: &TradingParameters, rng: &mut StdRng) -> Vec<Individual> {
        let mut population = Vec::with_capacity(self.population_size);

        let current_chromosome = current.to_chromosome(&self.bounds);
        population.push(Individual {
            chromosome: current_chromosome.clone(),
            fitness: 0.0,
        });

        for _ in 0..10 {
            let mut mutated = current_chromosome.clone();
            mutated.mutate(0.3, rng);
            population.push(Individual {
                chromosome: mutated,
                fitness: 0.0,
            });
        }

        while population.len() < self.population_size {
            population.push(Individual {
                chromosome: Chromosome::random(rng),
                fitness: 0.0,
            });
        }

        population
    }

    fn tournament_select<'a>(&self, population: &'a [Individual], rng: &mut StdRng) -> &'a Individual {
        let tournament_size = 3;
        let mut best: Option<&Individual> = None;

        for _ in 0..tournament_size {
            let idx = rng.gen_range(0..population.len());
            let candidate = &population[idx];
            if best.is_none() || candidate.fitness > best.unwrap().fitness {
                best = Some(candidate);
            }
        }

        best.unwrap()
    }

    fn evaluate_fitness(&self, chromosome: &Chromosome, trades: &[TradeOutcome]) -> f64 {
        let params = TradingParameters::from_chromosome(chromosome, &self.bounds);

        let mut total_pnl = 0.0;
        let mut wins = 0;
        let mut losses = 0;
        let mut total_trades = 0;
        let mut max_drawdown = 0.0;
        let mut peak_equity = 0.0;
        let mut equity = 0.0;

        for trade in trades {
            if !self.would_take_trade(trade, &params) {
                continue;
            }

            total_trades += 1;
            let pnl = trade.total_pnl * params.kelly_multiplier / 0.25;
            equity += pnl;
            total_pnl += pnl;

            if pnl > 0.0 {
                wins += 1;
            } else {
                losses += 1;
            }

            if equity > peak_equity {
                peak_equity = equity;
            }
            let drawdown = (peak_equity - equity) / peak_equity.max(1.0);
            if drawdown > max_drawdown {
                max_drawdown = drawdown;
            }
        }

        if total_trades < 5 {
            return -1.0;
        }

        let win_rate = wins as f64 / total_trades as f64;
        let avg_pnl = total_pnl / total_trades as f64;

        let profit_factor = if losses > 0 && wins > 0 {
            (wins as f64 * avg_pnl.abs()) / (losses as f64 * avg_pnl.abs() + 0.001)
        } else {
            1.0
        };

        let fitness = (total_pnl / 100.0)
            * (1.0 + win_rate)
            * (1.0 - max_drawdown * 0.5)
            * profit_factor.sqrt();

        fitness.max(-10.0)
    }

    fn would_take_trade(&self, trade: &TradeOutcome, params: &TradingParameters) -> bool {
        let basis_ok = trade.entry_basis.abs() >= params.min_basis_pct;
        let funding_ok = trade.entry_funding_apr.abs() >= params.min_funding_apr;
        let confidence_ok = trade.entry_confidence >= params.confidence_threshold;
        let hold_ok = trade.hold_hours <= params.max_hold_hours;

        basis_ok && funding_ok && confidence_ok && hold_ok
    }

    pub async fn get_history(&self) -> Vec<OptimizationResult> {
        self.history.read().await.clone()
    }

    pub fn start_background_task(self: Arc<Self>) {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));

            loop {
                interval.tick().await;

                if self.should_optimize().await {
                    info!("Starting scheduled optimization...");
                    if let Some(result) = self.optimize().await {
                        info!(
                            "Optimization completed: {:.2}% fitness improvement",
                            result.fitness_improvement * 100.0
                        );
                    }
                }
            }
        });
    }
}

fn limit_change(old: f64, new: f64, max_change_pct: f64) -> f64 {
    let max_delta = old * max_change_pct;
    let delta = new - old;
    old + delta.clamp(-max_delta, max_delta)
}
