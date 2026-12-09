//! A suite of checks against a wallet service, with the CLI a real suite
//! would have: `list`, `example-config` and `run`. The service is an
//! in-memory stand-in, where a real suite would call one over the network.
//!
//! ```sh
//! cargo run --example wallet -- list
//! cargo run --example wallet -- example-config
//! cargo run --example wallet -- run examples/configs/wallet.yaml \
//!     --defaults '{"operator_key": "op_example"}'
//! ```
//!
//! Its steps check parameters before anything runs (`validate`), output
//! values for later runs, decide their outputs from their parameters
//! (`sign_up_many`), and take a secret at run time that tis-rs never quotes
//! back (`deposit`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Mutex, MutexGuard, PoisonError};

use clap::{Parser, Subcommand};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use tis_rs::{Step, Tis};
use tracing::{Level, info};

// The service under test.

/// The countries users can sign up in, with their calling codes.
const COUNTRIES: [(&str, &str); 3] = [("KE", "+254"), ("PH", "+63"), ("US", "+1")];

/// Shared by every step, as a real service would be.
static WALLET: Mutex<Wallet> = Mutex::new(Wallet {
    balances: BTreeMap::new(),
    sends: BTreeMap::new(),
});

struct Wallet {
    /// Each account's balance, by MSISDN.
    balances: BTreeMap<String, u64>,
    /// Each send, by its ID.
    sends: BTreeMap<String, Sent>,
}

struct Sent {
    from: String,
    to: String,
    amount: u64,
    refunded: bool,
}

/// The wallet, even if a step panicked while holding it: steps check what
/// they need before they change anything.
fn wallet() -> MutexGuard<'static, Wallet> {
    WALLET.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Wallet {
    fn sign_up(&mut self, country: &str) -> String {
        let (_, code) = COUNTRIES
            .iter()
            .find(|(name, _)| *name == country)
            .expect("the country was validated");
        // 555 numbers are fictional.
        let msisdn = format!("{code}555{:07}", self.balances.len() + 1);
        self.balances.insert(msisdn.clone(), 0);
        msisdn
    }

    fn balance(&self, msisdn: &str) -> u64 {
        *self
            .balances
            .get(msisdn)
            .unwrap_or_else(|| panic!("no account {msisdn}"))
    }

    fn deposit(&mut self, operator_key: &str, to: &str, amount: u64) {
        // Quotes the key, as a careless message might. When the key was given
        // at run time, tis-rs logs `defaults.operator_key` in its place.
        assert!(
            operator_key.starts_with("op_"),
            "{operator_key:?} isn't an operator key"
        );
        let balance = self.balance(to);
        self.balances.insert(to.to_owned(), balance + amount);
    }

    fn transfer(&mut self, from: &str, to: &str, amount: u64) {
        let (available, received) = (self.balance(from), self.balance(to));
        assert!(
            available >= amount,
            "{from} has {available}, less than {amount}"
        );
        self.balances.insert(from.to_owned(), available - amount);
        self.balances.insert(to.to_owned(), received + amount);
    }

    fn send(&mut self, from: &str, to: &str, amount: u64) -> String {
        self.transfer(from, to, amount);
        let tx_id = format!("tx-{}", self.sends.len() + 1);
        let sent = Sent {
            from: from.to_owned(),
            to: to.to_owned(),
            amount,
            refunded: false,
        };
        self.sends.insert(tx_id.clone(), sent);
        tx_id
    }

    fn refund(&mut self, tx_id: &str) {
        let sent = self
            .sends
            .get(tx_id)
            .unwrap_or_else(|| panic!("no send {tx_id}"));
        assert!(!sent.refunded, "{tx_id} was refunded already");
        let (from, to, amount) = (sent.to.clone(), sent.from.clone(), sent.amount);
        self.transfer(&from, &to, amount);
        self.sends.get_mut(tx_id).expect("found above").refunded = true;
    }
}

// Steps.

/// A config can run this as `sign_up: {}`, or `sign_up: null`, as its
/// parameters are all optional.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignUp {
    /// Where to sign up: the US if omitted.
    country: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct SignedUp {
    msisdn: String,
}

impl Step for SignUp {
    type Output = SignedUp;

    fn name() -> String {
        "sign_up".to_owned()
    }

    fn about() -> String {
        "A new user signs up, in `country` if given, and outputs their `msisdn`".to_owned()
    }

    fn example() -> Self {
        SignUp {
            country: Some("PH".to_owned()),
        }
    }

    fn validate(&self) -> Result<(), String> {
        check_country(self.country.as_deref())
    }

    async fn run(self) -> SignedUp {
        let msisdn = wallet().sign_up(self.country.as_deref().unwrap_or("US"));
        SignedUp { msisdn }
    }
}

/// Its output has a field for each name it's given, so its parameters decide
/// which outputs it has.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignUpMany {
    names: Vec<String>,
    country: Option<String>,
}

impl Step for SignUpMany {
    /// Each new user's MSISDN, by name.
    type Output = BTreeMap<String, String>;

    fn name() -> String {
        "sign_up_many".to_owned()
    }

    fn about() -> String {
        "New users named `names` sign up, in `country` if given, outputting their MSISDNs by name"
            .to_owned()
    }

    fn example() -> Self {
        SignUpMany {
            names: vec!["alice".to_owned(), "bob".to_owned()],
            country: Some("KE".to_owned()),
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.names.is_empty() {
            return Err("`names` is empty".to_owned());
        }
        if self.names.iter().collect::<BTreeSet<_>>().len() < self.names.len() {
            return Err("`names` has a name more than once".to_owned());
        }
        check_country(self.country.as_deref())
    }

    /// The default reads the fields from `Output`'s type, which, being a
    /// map, doesn't name them.
    fn outputs(&self) -> Vec<String> {
        self.names.clone()
    }

    async fn run(self) -> BTreeMap<String, String> {
        let country = self.country.as_deref().unwrap_or("US");
        let mut wallet = wallet();
        self.names
            .into_iter()
            .map(|name| (name, wallet.sign_up(country)))
            .collect()
    }
}

/// The operator's key is a secret, so a config names it as
/// `defaults.operator_key` and the key itself is given at run time.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Deposit {
    to: String,
    amount: u64,
    operator_key: String,
}

impl Step for Deposit {
    type Output = ();

    fn name() -> String {
        "deposit".to_owned()
    }

    fn about() -> String {
        "An operator deposits `amount` to `to`. Give `operator_key` with --defaults".to_owned()
    }

    fn example() -> Self {
        Deposit {
            to: "defaults.user_a".to_owned(),
            amount: 100,
            operator_key: "defaults.operator_key".to_owned(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        check_amount(self.amount)
    }

    async fn run(self) {
        wallet().deposit(&self.operator_key, &self.to, self.amount);
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SendTokens {
    from: String,
    to: String,
    amount: u64,
}

#[derive(Serialize, JsonSchema)]
struct SentTokens {
    tx_id: String,
}

impl Step for SendTokens {
    type Output = SentTokens;

    fn name() -> String {
        "send_tokens".to_owned()
    }

    fn about() -> String {
        "`from` sends `amount` to `to`, and the send's `tx_id` is output".to_owned()
    }

    fn example() -> Self {
        SendTokens {
            from: "defaults.user_a".to_owned(),
            to: "defaults.user_b".to_owned(),
            amount: 10,
        }
    }

    /// Where `from` or `to` is an earlier run's output, this runs when this
    /// step's turn comes, as the output isn't known before.
    fn validate(&self) -> Result<(), String> {
        if self.from == self.to {
            return Err("`from` and `to` are the same account".to_owned());
        }
        check_amount(self.amount)
    }

    async fn run(self) -> SentTokens {
        let tx_id = wallet().send(&self.from, &self.to, self.amount);
        // Logged inside the step's span, so it carries the step's name.
        info!(%tx_id, "sent");
        SentTokens { tx_id }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Refund {
    tx_id: String,
}

impl Step for Refund {
    type Output = ();

    fn name() -> String {
        "refund".to_owned()
    }

    fn about() -> String {
        "The recipient of the send `tx_id` refunds it".to_owned()
    }

    fn example() -> Self {
        Refund {
            tx_id: "tx-1".to_owned(),
        }
    }

    async fn run(self) {
        wallet().refund(&self.tx_id);
        info!(tx_id = %self.tx_id, "refunded");
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckBalance {
    of: String,
    equals: u64,
}

impl Step for CheckBalance {
    type Output = ();

    fn name() -> String {
        "check_balance".to_owned()
    }

    fn about() -> String {
        "The balance of `of` equals `equals`".to_owned()
    }

    fn example() -> Self {
        CheckBalance {
            of: "defaults.user_a".to_owned(),
            equals: 90,
        }
    }

    async fn run(self) {
        let balance = wallet().balance(&self.of);
        assert_eq!(balance, self.equals, "the balance of {}", self.of);
    }
}

fn check_country(country: Option<&str>) -> Result<(), String> {
    match country {
        Some(country) if !COUNTRIES.iter().any(|(name, _)| *name == country) => {
            let names: Vec<&str> = COUNTRIES.iter().map(|(name, _)| *name).collect();
            Err(format!(
                "`country` must be one of {}, not {country}",
                names.join(", ")
            ))
        }
        _ => Ok(()),
    }
}

fn check_amount(amount: u64) -> Result<(), String> {
    if amount == 0 {
        return Err("`amount` must be more than 0".to_owned());
    }
    Ok(())
}

fn tis() -> Tis {
    // `example-config` defines these for the steps' examples to name.
    // `operator_key` isn't one: it's a secret, given only at run time.
    let mut tis =
        Tis::new().with_example_defaults([("user_a", "+15550000001"), ("user_b", "+15550000002")]);
    tis.register::<SignUp>()
        .register::<SignUpMany>()
        .register::<Deposit>()
        .register::<SendTokens>()
        .register::<Refund>()
        .register::<CheckBalance>();
    tis
}

// The CLI.

/// Checks a wallet service, running the steps a config chooses.
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lists the steps a config can run, with example parameters and outputs.
    List {
        /// Shows parameters as JSON rather than YAML.
        #[arg(long)]
        json: bool,
    },
    /// Prints a config that runs every step once, to start one from.
    ExampleConfig {
        /// Prints JSON rather than YAML.
        #[arg(long)]
        json: bool,
    },
    /// Checks a whole config, then runs it.
    Run {
        /// The config, JSON or YAML, or `-` to read it from stdin.
        config: PathBuf,
        /// A JSON object of defaults, added to the config's and overriding
        /// any it names too. Secrets go here: tis-rs never quotes these
        /// values in errors or failures.
        #[arg(long)]
        defaults: Option<String>,
        /// Also logs the name of each output stored.
        #[arg(long, short)]
        verbose: bool,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let tis = tis();
    let (path, defaults, verbose) = match Cli::parse().command {
        Command::List { json } => {
            print!("{}", tis.list(!json));
            return ExitCode::SUCCESS;
        }
        Command::ExampleConfig { json } => {
            print!("{}", tis.example_config(!json));
            return ExitCode::SUCCESS;
        }
        Command::Run {
            config,
            defaults,
            verbose,
        } => (config, defaults, verbose),
    };

    // Parsed here rather than as clap's `value_parser`, as clap's error would
    // quote the value, secrets and all.
    let defaults = match defaults.as_deref().map(tis_rs::parse_defaults) {
        None => Map::new(),
        Some(Ok(defaults)) => defaults,
        Some(Err(err)) => {
            eprintln!("--defaults: {err}");
            return ExitCode::from(2);
        }
    };
    let config = match tis.read_config(&path, &defaults) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("invalid config: {err}");
            return ExitCode::from(2);
        }
    };

    tracing_subscriber::fmt()
        .with_max_level(if verbose { Level::DEBUG } else { Level::INFO })
        .with_target(false)
        .without_time()
        .init();
    if tis.run(config).await.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::Value;
    use tis_rs::Report;

    use super::*;

    fn defaults(operator_key: &str) -> Map<String, Value> {
        Map::from_iter([("operator_key".to_owned(), operator_key.into())])
    }

    fn path(config: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/configs")
            .join(config)
    }

    async fn run(config: &str, defaults: &Map<String, Value>) -> Report {
        let tis = tis();
        let config = tis
            .read_config(&path(config), defaults)
            .unwrap_or_else(|err| panic!("{config}: {err}"));
        tis.run(config).await
    }

    #[test]
    fn the_example_config_is_valid() {
        let tis = tis();
        for yaml in [false, true] {
            if let Err(err) = tis.parse_config(&tis.example_config(yaml), &defaults("op_test")) {
                panic!("{err} (yaml: {yaml})");
            }
        }
    }

    #[tokio::test]
    async fn the_passing_configs_pass() {
        for config in ["wallet.yaml", "wallet-many.json"] {
            let report = run(config, &defaults("op_test")).await;
            assert!(report.passed(), "{config}: {:?} failed", report.failed);
        }
    }

    #[tokio::test]
    async fn the_failing_config_fails_where_it_says() {
        let report = run("wallet-failures.yaml", &defaults("not-an-operator-key")).await;
        assert_eq!(report.total, 7);
        assert_eq!(
            report.failed,
            ["deposit", "send_tokens", "refund", "check_balance[0]"]
        );
    }

    #[test]
    fn the_invalid_config_is_rejected() {
        let err = tis()
            .read_config(&path("wallet-invalid.yaml"), &Map::new())
            .err()
            .expect("is rejected");
        assert_eq!(
            err,
            "sign_up[1]: `country` must be one of KE, PH, US, not GB"
        );
    }
}
