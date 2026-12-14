//! Print the Miuni configuration schema or effective defaults.
//!
//! ```sh
//! cargo run -q -p miuni-config --bin miuni-config-schema -- json
//! cargo run -q -p miuni-config --bin miuni-config-schema -- markdown > docs/config.md
//! cargo run -q -p miuni-config --bin miuni-config-schema -- defaults
//! ```

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "json".to_owned());
    match mode.as_str() {
        "json" => print!("{}", miuni_config::schema_json()),
        "markdown" | "md" => print!("{}", miuni_config::schema_markdown()),
        "defaults" => print!("{}", miuni_config::Config::default().to_json()),
        "--help" | "-h" | "help" => {
            println!("usage: miuni-config-schema [json|markdown|defaults]");
            println!("  json      schema metadata for a settings UI");
            println!("  markdown  human-readable option table");
            println!("  defaults  effective default configuration as JSON");
        }
        other => {
            eprintln!("unknown mode: {other}");
            std::process::exit(2);
        }
    }
}
