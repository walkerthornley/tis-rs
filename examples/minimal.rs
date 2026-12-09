//! The smallest complete suite: two steps, a config read from a file, and an
//! exit code that says whether every run passed.
//!
//! ```sh
//! cargo run --example minimal -- examples/configs/minimal.yaml
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tis_rs::{Step, Tis};

/// Adds two numbers. Its fields are the parameters a config gives it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    a: i64,
    b: i64,
}

/// What `add` outputs. A config can store `sum` for later runs.
#[derive(Serialize, JsonSchema)]
struct Sum {
    sum: i64,
}

impl Step for Add {
    type Output = Sum;

    fn name() -> String {
        "add".to_owned()
    }

    fn about() -> String {
        "Adds `a` and `b`".to_owned()
    }

    fn example() -> Self {
        Add { a: 1, b: 2 }
    }

    async fn run(self) -> Sum {
        // A step fails by panicking.
        let sum = self.a.checked_add(self.b).expect("the sum overflows");
        Sum { sum }
    }
}

/// Checks a value, such as an earlier run's output. Outputs nothing.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    value: Value,
    equals: Value,
}

impl Step for Expect {
    type Output = ();

    fn name() -> String {
        "expect".to_owned()
    }

    fn about() -> String {
        "`value` equals `equals`".to_owned()
    }

    fn example() -> Self {
        Expect {
            value: 3.into(),
            equals: 3.into(),
        }
    }

    async fn run(self) {
        assert_eq!(self.value, self.equals);
    }
}

fn tis() -> Tis {
    let mut tis = Tis::new();
    tis.register::<Add>().register::<Expect>();
    tis
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().without_time().init();

    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: minimal <CONFIG>, or - to read it from stdin");
        return ExitCode::from(2);
    };
    let tis = tis();
    // Checks the whole config before any step starts.
    let config = match tis.read_config(&path, &Map::new()) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("invalid config: {err}");
            return ExitCode::from(2);
        }
    };
    if tis.run(config).await.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[tokio::test]
    async fn its_config_passes() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/configs/minimal.yaml");
        let tis = tis();
        let config = tis.read_config(&path, &Map::new()).expect("parses");
        assert!(tis.run(config).await.passed());
    }
}
