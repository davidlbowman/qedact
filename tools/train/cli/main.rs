use cli::{fail, read_file, workspace_path, Flags};
use random::SplitMix64;
use std::time::Instant;
use train::{parse_example, Labeler, Network, Optimizer, PackedWeights, Sequence, Settings, ShardGradients, Tally, Update, Weights, STANFORD_LABELS_BY_ENTITY};

const USAGE: &str = "trainer: fine-tunes a BERT token classifier on labeled text, on the CPU.

trainer --base DIR --examples FILE --out DIR [flags]

  --base DIR              the model to start from: config.json, vocab.txt, model.safetensors
  --examples FILE         labeled texts, one JSON object per line, as tools/eval's corpus files
  --out DIR               where the fine-tuned model and its checkpoints go
  --validation FILE       labeled texts scored at each checkpoint
  --epochs N              passes over the examples (1)
  --tokens-per-step N     tokens in each optimizer step (2048)
  --learning-rate X       the peak learning rate (3e-5)
  --warmup-fraction X     the share of steps spent warming up (0.06)
  --weight-decay X        AdamW's decoupled weight decay, on matrices only (0.01)
  --largest-gradient-norm X   gradients are scaled down past this norm (1.0)
  --threads N             threads (4)
  --frozen-layers N       keep the embeddings and the lowest N encoder layers as they are (0)
  --seed N                the order of the examples (1)
  --checkpoint-every N    steps between checkpoints (250)
  --log-every N           steps between progress lines (10)
  --entity ENTITY=LABEL   train an entity as a model label; repeat; replaces the stanford defaults
  --resume                continue from the checkpoint in --out
  --stop-at N             save and stop at step N of the schedule";

const TRAINING_STATE: &str = "training.json";
const OPTIMIZER_STATE: &str = "optimizer.safetensors";
const MODEL_FILE: &str = "model.safetensors";
const COPIED_FILES: &[&str] = &["config.json", "vocab.txt"];
const FIRST_MOMENTS: &str = "first_moments";
const SECOND_MOMENTS: &str = "second_moments";

struct Options {
    base: String,
    examples: String,
    out: String,
    validation: Option<String>,
    epochs: usize,
    tokens_per_step: usize,
    learning_rate: f32,
    warmup_fraction: f32,
    weight_decay: f32,
    largest_gradient_norm: f32,
    threads: usize,
    frozen_layers: usize,
    seed: u64,
    checkpoint_every: u64,
    log_every: u64,
    labels_by_entity: Vec<(String, String)>,
    resume: bool,
    stop_at: Option<u64>,
}

fn options() -> Options {
    let mut flags = Flags::new(USAGE);
    let mut options = Options {
        base: String::new(),
        examples: String::new(),
        out: String::new(),
        validation: None,
        epochs: 1,
        tokens_per_step: 2048,
        learning_rate: 3e-5,
        warmup_fraction: 0.06,
        weight_decay: 0.01,
        largest_gradient_norm: 1.0,
        threads: 4,
        frozen_layers: 0,
        seed: 1,
        checkpoint_every: 250,
        log_every: 10,
        labels_by_entity: Vec::new(),
        resume: false,
        stop_at: None,
    };
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--base" => options.base = workspace_path(&flags.value(&flag)),
            "--examples" => options.examples = flags.value(&flag),
            "--out" => options.out = workspace_path(&flags.value(&flag)),
            "--validation" => options.validation = Some(flags.value(&flag)),
            "--epochs" => options.epochs = flags.number(&flag),
            "--tokens-per-step" => options.tokens_per_step = flags.number(&flag),
            "--learning-rate" => options.learning_rate = flags.number(&flag),
            "--warmup-fraction" => options.warmup_fraction = flags.number(&flag),
            "--weight-decay" => options.weight_decay = flags.number(&flag),
            "--largest-gradient-norm" => options.largest_gradient_norm = flags.number(&flag),
            "--threads" => options.threads = flags.number(&flag),
            "--frozen-layers" => options.frozen_layers = flags.number(&flag),
            "--seed" => options.seed = flags.number(&flag),
            "--checkpoint-every" => options.checkpoint_every = flags.number::<u64>(&flag).max(1),
            "--log-every" => options.log_every = flags.number::<u64>(&flag).max(1),
            "--entity" => {
                let pair = flags.value(&flag);
                let Some((entity, label)) = pair.split_once('=') else { fail(&format!("--entity takes ENTITY=LABEL, not {pair}")) };
                options.labels_by_entity.push((entity.to_string(), label.to_string()));
            }
            "--resume" => options.resume = true,
            "--stop-at" => options.stop_at = Some(flags.number(&flag)),
            _ => flags.unknown(&flag),
        }
    }
    if options.base.is_empty() || options.examples.is_empty() || options.out.is_empty() {
        fail(USAGE);
    }
    if options.labels_by_entity.is_empty() {
        options.labels_by_entity = STANFORD_LABELS_BY_ENTITY.iter().map(|(entity, label)| (entity.to_string(), label.to_string())).collect();
    }
    options
}

struct Position {
    epoch: u64,
    next_example: usize,
}

fn read_sequences(path: &str, labeler: &Labeler, tokenizer: &ner::Tokenizer, max_positions: usize) -> Vec<Sequence> {
    read_file(path)
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            let example = parse_example(line).unwrap_or_else(|error| fail(&format!("{path}:{}: {error}", index + 1)));
            labeler.sequence(tokenizer, &example, max_positions)
        })
        .collect()
}

fn shuffled_order(count: usize, seed: u64, epoch: u64) -> Vec<usize> {
    let mut random = SplitMix64::new(seed.wrapping_mul(1_000_003).wrapping_add(epoch));
    let mut order: Vec<usize> = (0..count).collect();
    random.shuffle(&mut order);
    order
}

fn labeled_tokens(sequences: &[Sequence]) -> usize {
    sequences.iter().map(|sequence| sequence.labels.iter().filter(|&&label| label >= 0).count()).sum()
}

fn validate(weights: &Weights, sequences: &[Sequence], threads: usize, tokens_per_step: usize) -> Tally {
    let packed = PackedWeights::new(weights, threads);
    let network = Network::new(weights, &packed, threads);
    let mut tally = Tally::default();
    let mut batch: Vec<Sequence> = Vec::new();
    let mut batch_tokens = 0;
    for sequence in sequences {
        batch_tokens += sequence.ids.len();
        batch.push(sequence.clone());
        if batch_tokens >= tokens_per_step {
            tally.add(network.tally(&batch));
            batch.clear();
            batch_tokens = 0;
        }
    }
    if !batch.is_empty() {
        tally.add(network.tally(&batch));
    }
    tally
}

fn next_batch(examples: &[Sequence], options: &Options, position: &mut Position, order: &mut Vec<usize>) -> Vec<usize> {
    let mut batch = Vec::new();
    let mut batch_tokens = 0;
    while batch_tokens < options.tokens_per_step {
        if position.next_example == examples.len() {
            position.epoch += 1;
            position.next_example = 0;
            *order = shuffled_order(examples.len(), options.seed, position.epoch);
            if position.epoch == options.epochs as u64 {
                break;
            }
        }
        let index = order[position.next_example];
        batch_tokens += examples[index].ids.len();
        batch.push(index);
        position.next_example += 1;
    }
    batch
}

fn count_steps(examples: &[Sequence], options: &Options) -> u64 {
    let mut position = Position { epoch: 0, next_example: 0 };
    let mut order = shuffled_order(examples.len(), options.seed, 0);
    let mut steps = 0;
    while position.epoch < options.epochs as u64 && !next_batch(examples, options, &mut position, &mut order).is_empty() {
        steps += 1;
    }
    steps
}

fn save(options: &Options, weights: &Weights, optimizer: &Optimizer, position: &Position) {
    let out = &options.out;
    std::fs::create_dir_all(out).unwrap_or_else(|error| fail(&format!("{out}: {error}")));
    for file in COPIED_FILES {
        let (from, to) = (format!("{}/{file}", options.base), format!("{out}/{file}"));
        if from != to {
            std::fs::copy(&from, &to).unwrap_or_else(|error| fail(&format!("{from}: {error}")));
        }
    }
    ner::write_safetensors(&format!("{out}/{MODEL_FILE}"), &weights.named_tensors()).unwrap_or_else(|error| fail(&error));
    let moments = [(FIRST_MOMENTS, vec![optimizer.first_moments.len()], optimizer.first_moments.as_slice()), (SECOND_MOMENTS, vec![optimizer.second_moments.len()], optimizer.second_moments.as_slice())];
    ner::write_safetensors(&format!("{out}/{OPTIMIZER_STATE}"), &moments).unwrap_or_else(|error| fail(&error));
    let state = format!(
        "{{\"steps_taken\":{},\"total_steps\":{},\"epoch\":{},\"next_example\":{},\"seed\":{}}}\n",
        optimizer.steps_taken, optimizer.settings.total_steps, position.epoch, position.next_example, options.seed
    );
    std::fs::write(format!("{out}/{TRAINING_STATE}"), state).unwrap_or_else(|error| fail(&format!("{out}/{TRAINING_STATE}: {error}")));
}

fn resume(options: &Options, weights: &mut Weights, optimizer: &mut Optimizer) -> Position {
    let out = &options.out;
    let state = json::parse(&read_file(&format!("{out}/{TRAINING_STATE}"))).unwrap_or_else(|error| fail(&format!("{TRAINING_STATE}: {}", error.reason)));
    let number = |key: &str| state.get(key).and_then(json::Value::as_u64).unwrap_or_else(|| fail(&format!("{TRAINING_STATE} has no {key}")));
    let tensors = ner::Tensors::read(&format!("{out}/{MODEL_FILE}")).unwrap_or_else(|error| fail(&error));
    let config = ner::Config::parse(&read_file(&format!("{out}/config.json"))).unwrap_or_else(|error| fail(&error));
    *weights = Weights::load(&tensors, &config).unwrap_or_else(|error| fail(&error));
    weights.layout.freeze_layers_below(options.frozen_layers);
    let moments = ner::Tensors::read(&format!("{out}/{OPTIMIZER_STATE}")).unwrap_or_else(|error| fail(&error));
    let count = weights.layout.parameter_count;
    optimizer.first_moments = moments.floats(FIRST_MOMENTS, &[count]).unwrap_or_else(|error| fail(&error));
    optimizer.second_moments = moments.floats(SECOND_MOMENTS, &[count]).unwrap_or_else(|error| fail(&error));
    optimizer.steps_taken = number("steps_taken");
    Position { epoch: number("epoch"), next_example: number("next_example") as usize }
}

struct Progress {
    started: Instant,
    steps_at_start: u64,
    window: Tally,
    window_tokens: usize,
    window_started: Instant,
}

impl Progress {
    fn new(started: Instant, steps_at_start: u64) -> Progress {
        Progress { started, steps_at_start, window: Tally::default(), window_tokens: 0, window_started: Instant::now() }
    }

    fn add(&mut self, tally: Tally, tokens: usize) {
        self.window.add(tally);
        self.window_tokens += tokens;
    }

    fn print_and_restart(&mut self, step: u64, total_steps: u64, epoch: u64, update: &Update) {
        let elapsed = self.started.elapsed().as_secs_f64();
        let steps_done = (step - self.steps_at_start).max(1) as f64;
        let remaining_seconds = elapsed / steps_done * (total_steps - step) as f64;
        println!(
            "step {step}/{total_steps} epoch {epoch} loss {:.4} accuracy {:.4} learning rate {:.2e} gradient norm {:.3} {:.0} tokens/s elapsed {elapsed:.0} s remaining {:.0} min",
            self.window.mean_loss(),
            self.window.accuracy(),
            update.learning_rate,
            update.gradient_norm,
            self.window_tokens as f64 / self.window_started.elapsed().as_secs_f64(),
            remaining_seconds / 60.0
        );
        *self = Progress::new(self.started, self.steps_at_start);
    }
}

fn schedule(options: &Options, total_steps: u64) -> Settings {
    Settings {
        peak_learning_rate: options.learning_rate,
        warmup_steps: ((total_steps as f32 * options.warmup_fraction) as u64).max(1),
        total_steps,
        weight_decay: options.weight_decay,
        first_moment_decay: 0.9,
        second_moment_decay: 0.999,
        epsilon: 1e-8,
        largest_gradient_norm: options.largest_gradient_norm,
    }
}

fn main() {
    let options = options();
    let started = Instant::now();
    let base = &options.base;
    let config = ner::Config::parse(&read_file(&format!("{base}/config.json"))).unwrap_or_else(|error| fail(&error));
    let tokenizer = ner::Tokenizer::new(&read_file(&format!("{base}/vocab.txt"))).unwrap_or_else(|error| fail(&error));
    let labeler = Labeler::new(&config.labels, &options.labels_by_entity).unwrap_or_else(|error| fail(&error));
    let tensors = ner::Tensors::read(&format!("{base}/{MODEL_FILE}")).unwrap_or_else(|error| fail(&error));
    let mut weights = Weights::load(&tensors, &config).unwrap_or_else(|error| fail(&error));
    weights.layout.freeze_layers_below(options.frozen_layers);
    drop(tensors);
    let examples = read_sequences(&options.examples, &labeler, &tokenizer, config.max_positions);
    let validation = options.validation.as_ref().map(|path| read_sequences(path, &labeler, &tokenizer, config.max_positions)).unwrap_or_default();
    let total_tokens: usize = examples.iter().map(|sequence| sequence.ids.len()).sum();
    let total_steps = count_steps(&examples, &options).max(1);
    let mut optimizer = Optimizer::new(schedule(&options, total_steps), weights.layout.parameter_count);
    let mut position = Position { epoch: 0, next_example: 0 };
    if options.resume {
        position = resume(&options, &mut weights, &mut optimizer);
    }
    println!(
        "{} examples, {total_tokens} tokens, {} validation; {total_steps} steps of {} tokens; {} parameters trained; loaded in {:.1} s",
        examples.len(),
        validation.len(),
        options.tokens_per_step,
        weights.layout.trained_parameter_count(),
        started.elapsed().as_secs_f64()
    );
    let mut gradients = vec![0.0f32; weights.layout.parameter_count];
    let mut shard_gradients = ShardGradients::new(weights.layout.parameter_count);
    let mut order = shuffled_order(examples.len(), options.seed, position.epoch);
    let mut progress = Progress::new(started, optimizer.steps_taken);
    while optimizer.steps_taken < options.stop_at.unwrap_or(total_steps).min(total_steps) && position.epoch < options.epochs as u64 {
        let batch = next_batch(&examples, &options, &mut position, &mut order);
        if batch.is_empty() {
            break;
        }
        let sequences: Vec<Sequence> = batch.iter().map(|&index| examples[index].clone()).collect();
        let token_weight = 1.0 / labeled_tokens(&sequences).max(1) as f32;
        let tally = shard_gradients.accumulate(&weights, &sequences, token_weight, &mut gradients, options.threads);
        let update = optimizer.step(&weights.layout, &mut weights.parameters, &mut gradients, options.threads);
        progress.add(tally, sequences.iter().map(|sequence| sequence.ids.len()).sum());
        let step = optimizer.steps_taken;
        if step % options.log_every == 0 || step == total_steps {
            progress.print_and_restart(step, total_steps, position.epoch, &update);
        }
        let is_last = step == total_steps || options.stop_at == Some(step);
        if step % options.checkpoint_every == 0 || is_last {
            save(&options, &weights, &optimizer, &position);
            let mut line = format!("checkpoint at step {step} in {}", options.out);
            if !validation.is_empty() {
                let tally = validate(&weights, &validation, options.threads, options.tokens_per_step);
                line.push_str(&format!("; validation loss {:.4} accuracy {:.4}", tally.mean_loss(), tally.accuracy()));
            }
            println!("{line}");
        }
    }
    println!("done in {:.0} min", started.elapsed().as_secs_f64() / 60.0);
}
