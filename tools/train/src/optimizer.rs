use crate::weights::Layout;

const SMALL_TENSOR: usize = 1 << 16;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub peak_learning_rate: f32,
    pub warmup_steps: u64,
    pub total_steps: u64,
    pub weight_decay: f32,
    pub first_moment_decay: f32,
    pub second_moment_decay: f32,
    pub epsilon: f32,
    pub largest_gradient_norm: f32,
}

impl Settings {
    pub fn learning_rate(&self, step: u64) -> f32 {
        if step < self.warmup_steps {
            return self.peak_learning_rate * (step + 1) as f32 / self.warmup_steps as f32;
        }
        let decaying_steps = self.total_steps.saturating_sub(self.warmup_steps).max(1);
        let remaining = self.total_steps.saturating_sub(step) as f32 / decaying_steps as f32;
        self.peak_learning_rate * remaining.clamp(0.0, 1.0)
    }
}

pub struct Optimizer {
    pub settings: Settings,
    pub first_moments: Vec<f32>,
    pub second_moments: Vec<f32>,
    pub steps_taken: u64,
}

pub struct Update {
    pub gradient_norm: f32,
    pub learning_rate: f32,
}

impl Optimizer {
    pub fn new(settings: Settings, parameter_count: usize) -> Optimizer {
        Optimizer { settings, first_moments: vec![0.0; parameter_count], second_moments: vec![0.0; parameter_count], steps_taken: 0 }
    }

    pub fn step(&mut self, layout: &Layout, parameters: &mut [f32], gradients: &mut [f32], threads: usize) -> Update {
        let gradient_norm = norm(gradients, threads);
        let clip_scale = if gradient_norm > self.settings.largest_gradient_norm { self.settings.largest_gradient_norm / gradient_norm } else { 1.0 };
        let learning_rate = self.settings.learning_rate(self.steps_taken);
        self.steps_taken += 1;
        let settings = self.settings;
        let first_correction = 1.0 - settings.first_moment_decay.powi(self.steps_taken as i32);
        let second_correction = 1.0 - settings.second_moment_decay.powi(self.steps_taken as i32);
        for entry in layout.entries.iter().filter(|entry| entry.trainable) {
            let decay = if entry.decays { settings.weight_decay } else { 0.0 };
            let range = entry.range.clone();
            let length = range.len();
            let threads_for_entry = if length < SMALL_TENSOR { 1 } else { threads.max(1) };
            let per_thread = length.div_ceil(threads_for_entry).max(1);
            let blocks = parameters[range.clone()]
                .chunks_mut(per_thread)
                .zip(gradients[range.clone()].chunks(per_thread))
                .zip(self.first_moments[range.clone()].chunks_mut(per_thread))
                .zip(self.second_moments[range].chunks_mut(per_thread));
            std::thread::scope(|scope| {
                for (((parameter_block, gradient_block), first_block), second_block) in blocks {
                    scope.spawn(move || {
                        for index in 0..parameter_block.len() {
                            let gradient = gradient_block[index] * clip_scale;
                            first_block[index] = settings.first_moment_decay * first_block[index] + (1.0 - settings.first_moment_decay) * gradient;
                            second_block[index] = settings.second_moment_decay * second_block[index] + (1.0 - settings.second_moment_decay) * gradient * gradient;
                            let corrected_first = first_block[index] / first_correction;
                            let corrected_second = second_block[index] / second_correction;
                            let parameter = parameter_block[index];
                            parameter_block[index] = parameter - learning_rate * (corrected_first / (corrected_second.sqrt() + settings.epsilon) + decay * parameter);
                        }
                    });
                }
            });
        }
        gradients.fill(0.0);
        Update { gradient_norm, learning_rate }
    }
}

fn norm(values: &[f32], threads: usize) -> f32 {
    let per_thread = values.len().div_ceil(threads.max(1)).max(1);
    let sums: Vec<f64> = std::thread::scope(|scope| {
        let handles: Vec<_> = values.chunks(per_thread).map(|block| scope.spawn(move || block.iter().map(|&value| value as f64 * value as f64).sum::<f64>())).collect();
        handles.into_iter().map(|handle| handle.join().unwrap_or(f64::NAN)).collect()
    });
    sums.iter().sum::<f64>().sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            peak_learning_rate: 1e-3,
            warmup_steps: 10,
            total_steps: 110,
            weight_decay: 0.0,
            first_moment_decay: 0.9,
            second_moment_decay: 0.999,
            epsilon: 1e-8,
            largest_gradient_norm: 1.0,
        }
    }

    #[test]
    fn warms_up_then_decays_to_zero() {
        let schedule = settings();
        assert!((schedule.learning_rate(0) - 1e-4).abs() < 1e-9);
        assert!((schedule.learning_rate(9) - 1e-3).abs() < 1e-9);
        assert!((schedule.learning_rate(60) - 5e-4).abs() < 1e-9);
        assert_eq!(schedule.learning_rate(110), 0.0);
        assert_eq!(schedule.learning_rate(500), 0.0);
    }

    #[test]
    fn norm_matches_the_plain_sum() {
        let values: Vec<f32> = (0..1000).map(|index| (index % 7) as f32 - 3.0).collect();
        let plain = values.iter().map(|&value| value as f64 * value as f64).sum::<f64>().sqrt() as f32;
        assert!((norm(&values, 5) - plain).abs() < 1e-3);
    }
}
