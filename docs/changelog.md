# Changelog

## 0.3.0

**After upgrading, passwords and keys are redacted too.** Where you used to see an API key, a token, a private key, a password after a label, or the login in a URL, you'll see `<SECRET>`. In AI prompts the provider gets a stand-in, and your app still gets the real value back. To leave them alone, add this to the policy:

```toml
[[detect.types]]
name = "SECRET"
enabled = false
```

- **It doesn't catch every secret.** On sets nothing was tuned on, 7.3% leaked from configs, logs and code, and 55.5% from a set written to be hard, with door codes, passphrases and passwords in chat. [More](https://github.com/davidlbowman/qedact/blob/main/docs/comparison.md#passwords-and-keys).
- **Every input is optional now.** You can run only the AI prompt proxy, the JSON scan API or the ClickHouse proxy, with no telemetry backend: `QEDACT_UPSTREAM` is needed only for telemetry. The ones you don't set stay off. [How](https://github.com/davidlbowman/qedact/blob/main/docs/configuration.md#turning-on-only-what-you-use).
- **`QEDACT_LISTEN=off`** turns off OTLP over HTTP, as `QEDACT_GRPC_LISTEN=off` already did for gRPC.
- **The demo page** now gives the leak rates from test sets other people made, not from our own.
- **The language model** is the same as in 0.2.0.

## 0.2.0

The first release: telemetry, AI prompts, JSON and ClickHouse INSERTs, redacted on their way.
