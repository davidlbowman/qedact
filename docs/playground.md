# The playground

`make demo` starts a local page at `http://127.0.0.1:14880`. Paste text into it, or pick one of its made-up samples, and it shows:

- your text, with each value that was found highlighted by type;
- the redacted result beside it;
- each finding's type, score, detector and reason. Choose one to select it in your text;
- how long it took.

It redacts in three ways:

- **Telemetry** replaces each value with its type, as the OTLP adapter does.
- **AI prompt** gives each value a stand-in, as the OpenRouter adapter does. The key is new at every start, so stand-ins differ between runs.
- **Strict telemetry** also hides everything that qedact can't account for.

## What a newcomer goes through

| Step | Time | What it gives |
|---|---|---|
| `./scripts/build-rattle.sh` | 4 to 6 hours on 12 cores, 32 GiB of memory, once | The compiler. Nothing runs without it |
| `make demo` | The first build also checks the proofs of Rattle's standard library, which alone takes about 5 minutes. After that, seconds | The page, with pattern rules only |
| `make models` | A 1.5 GB download | Two language models, one not yet tuned |
| `make train` | About 30 minutes on 4 cores | The tuned model, so qedact's full default |

The page works after any step from the second on. It says at the top which models are loaded and what that costs:

| Loaded | Leak on the test set | False alarms per 1,000 texts |
|---|---:|---:|
| Pattern rules only | not measured; most names and places in sentences are missed | not measured |
| With the models from `make models` | 3.1% | 282 |
| With the tuned model, the default | 0.9% | 205 |

Only the playground settles for less than the full set. `qedact` itself won't start if a model in its policy is missing.

## In Docker

After `make image`, `docker compose up playground` serves the same page. Set `PLAYGROUND_PORT` to use another port.

## Privacy

- It listens on `127.0.0.1` only, and answers only requests addressed to `localhost` or `127.0.0.1`, so another site can't reach it through your browser.
- It never logs or stores what you paste. The detector's caches and learning are off.
- The page is one file that loads nothing from outside. Pasted text is only ever shown as text, and a strict Content-Security-Policy blocks any script but the page's own.

## How it differs from the service

- The service learns from repeated log lines: which parts of a line vary, and what they hold. The playground reads each text by itself, so strict mode hides more here than on telemetry it has seen before.
- Under a key that the policy always redacts, the service replaces a whole nested object. The playground replaces the values inside it.
- One text can be up to 64 KB.

## Settings

| Variable | Default | |
|---|---|---|
| `PLAYGROUND_LISTEN` | `127.0.0.1:14880` | the address to listen on |
| `PLAYGROUND_POLICY` | `apps/qedact/qedact.toml` | the policy |
| `PLAYGROUND_MODELS` | `models` | the models' folder |
| `NER_THREADS` | one per core | threads for the models |
