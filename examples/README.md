# Examples

Two suites, and configs for them in [configs](configs). Run the commands
below from the repository root.

## minimal

[minimal.rs](minimal.rs) is the smallest complete suite: an `add` step that
outputs a sum, an `expect` step that checks it, a config read from a file, and
an exit code that says whether every run passed.

```sh
cargo run --example minimal -- examples/configs/minimal.yaml
```

## wallet

[wallet.rs](wallet.rs) checks a wallet service through the CLI a real suite
would have. The service is an in-memory stand-in, so it runs anywhere and
starts empty each time.

```sh
cargo run --example wallet -- list              # steps, example parameters, outputs
cargo run --example wallet -- example-config    # a config to start one from
cargo run --example wallet -- run examples/configs/wallet.yaml \
    --defaults '{"operator_key": "op_example"}'
```

`run` exits with 0 if every run passed, 1 if any failed, and 2 if the config
or `--defaults` was rejected before anything ran. Add `-v` to log the name of
each output as it's stored.

Each step shows a part of the `Step` trait:

| Step | Shows |
|---|---|
| `sign_up` | Parameters that are all optional, so a config can give `{}` or `null`, and `validate` |
| `sign_up_many` | `outputs`, overridden because its parameters decide its output's fields |
| `deposit` | A secret parameter, given at run time |
| `send_tokens` | `validate` on parameters that use outputs, which runs at the step's turn; logging from inside a step |
| `refund` | A parameter taken from an earlier run's output |
| `check_balance` | Failing with `assert_eq!` |

## Configs

| Config | For | What happens |
|---|---|---|
| [minimal.yaml](configs/minimal.yaml) | `minimal` | Passes |
| [wallet.yaml](configs/wallet.yaml) | `wallet` | Passes. Defaults, outputs, and a step run more than once |
| [wallet-many.json](configs/wallet-many.json) | `wallet` | Passes. JSON, `sign_up_many`, and `null` parameters |
| [wallet-failures.yaml](configs/wallet-failures.yaml) | `wallet` | 4 of 7 runs fail, including one that needs a failed run's output |
| [wallet-invalid.yaml](configs/wallet-invalid.yaml) | `wallet` | Rejected before any step starts |

Each config's comments give the command to run it with. The `wallet` ones
that deposit need `--defaults '{"operator_key": "op_example"}'`, or any key
starting with `op_`.

`cargo test` runs these too: `test = true` in Cargo.toml builds the examples'
own tests, which check that each config passes, fails, or is rejected as its
comments say. When you change a config, update its test.

## Secrets

`deposit` takes an operator key, which stands in for a real secret such as a
signing key. No config contains it. They name it as `defaults.operator_key`,
and the key is given at run time with `--defaults`. Without it, the config is
rejected:

```
invalid config: deposit: no default named `operator_key`
```

tis-rs writes `defaults.operator_key` wherever the key would appear in an
error or a logged failure. `wallet-failures.yaml`, run with a key the service
rejects, shows this. The service's panic message quotes the key, but the log
doesn't:

```
$ cargo run -q --example wallet -- run examples/configs/wallet-failures.yaml \
    --defaults '{"operator_key": "not-an-operator-key"}'
 INFO step{name=sign_up[0]}: running
 INFO step{name=sign_up[0]}: passed elapsed=40.9µs
 INFO step{name=sign_up[1]}: running
 INFO step{name=sign_up[1]}: passed elapsed=15.9µs
 INFO step{name=deposit}: running
 INFO step{name=deposit}: failed elapsed=342.1µs failure="defaults.operator_key" isn't an operator key (at examples/wallet.rs:82:9)
 INFO step{name=send_tokens}: running
 INFO step{name=send_tokens}: failed elapsed=106.6µs failure=+15550000001 has 0, less than 20 (at examples/wallet.rs:92:9)
 INFO step{name=refund}: running
 INFO step{name=refund}: failed elapsed=1.9µs failure=`outputs.first_send` wasn't stored, as the step outputting it failed
 INFO step{name=check_balance[0]}: running
 INFO step{name=check_balance[0]}: failed elapsed=93.7µs failure=assertion `left == right` failed: the balance of +15550000002
  left: 0
 right: 20 (at examples/wallet.rs:366:9)
 INFO step{name=check_balance[1]}: running
 INFO step{name=check_balance[1]}: passed elapsed=9.3µs
 INFO 4 of 7 steps failed failed=deposit, send_tokens, refund, check_balance[0]
```

Only tis-rs's own errors and failures are redacted. A suite's own logs aren't,
so a step shouldn't log its secret parameters.

`wallet` parses `--defaults` itself rather than as clap's `value_parser`. When
a value parser fails, clap's error quotes the value, secret and all.
`tis_rs::parse_defaults` doesn't.

A key given on the command line goes into shell history and the process list.
For a real key, expand it from an environment variable, which keeps it out of
shell history but not out of the process list:

```sh
cargo run --example wallet -- run examples/configs/wallet.yaml \
    --defaults "{\"operator_key\": \"$OPERATOR_KEY\"}"
```
