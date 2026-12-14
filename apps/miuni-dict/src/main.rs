//! `miuni-dict`: import Rime-style YAML, Mozc or generic TSV dictionaries.
//!
//! Chinese defaults to the Rime-style YAML importer and Japanese to Mozc:
//!
//! ```sh
//! miuni-dict import --language zh --input wanxiang.dict.yaml --output zh.tsv
//! miuni-dict import --language ja --input dictionary00.txt --output ja.tsv
//! ```
//!
//! Inputs may be repeated or be a directory. Nothing is downloaded; the user
//! chooses the source and is responsible for its licence.

use std::path::{Path, PathBuf};

use miuni_dict::Dictionary;
use miuni_dict::import::{ImportFilter, ImportFormat, import_file};
use miuni_dict::userdict::UserDictStore;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h" | "help") {
        print_help();
        return;
    }

    let result = match args[0].as_str() {
        "import" => run_import(&args[1..]),
        "check" => run_check(&args[1..]),
        "user" => run_user(&args[1..]),
        other => Err(format!("unknown command: {other}")),
    };

    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
}

fn run_import(args: &[String]) -> Result<(), String> {
    let mut inputs: Vec<String> = Vec::new();
    let mut output: Option<String> = None;
    let mut language: Option<String> = None;
    let mut format: Option<String> = None;
    let mut filter: Option<String> = None;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--input" | "-i" => {
                index += 1;
                inputs.push(args.get(index).cloned().ok_or("--input needs a path")?);
            }
            "--output" | "-o" => {
                index += 1;
                output = Some(args.get(index).cloned().ok_or("--output needs a path")?);
            }
            "--language" | "-l" => {
                index += 1;
                language = Some(
                    args.get(index)
                        .cloned()
                        .ok_or("--language needs zh or ja")?,
                );
            }
            "--format" | "-f" => {
                index += 1;
                format = Some(args.get(index).cloned().ok_or("--format needs a value")?);
            }
            "--filter" => {
                index += 1;
                filter = Some(args.get(index).cloned().ok_or("--filter needs a value")?);
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }

    if inputs.is_empty() {
        return Err("at least one --input is required".to_owned());
    }
    let output = output.ok_or("--output is required")?;

    let language_name = language.as_deref().unwrap_or("zh");
    let (format, filter) =
        resolve_format_filter(language_name, format.as_deref(), filter.as_deref())?;

    let files = collect_inputs(&inputs)?;
    let mut merged = Dictionary::new();
    let mut skipped = 0;
    for file in &files {
        let (dictionary, report) = import_file(file, format, filter)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        skipped += report.skipped;
        merged.merge(dictionary);
    }

    let header = format!(
        "# Imported by miuni-dict: format={}, filter={:?}, files={}.\n\
         # Verify the source licence before redistributing this dictionary.\n\
         # code<TAB>surface<TAB>weight\n",
        format.id(),
        filter,
        files.len()
    );
    let body = merged.to_tsv();
    if output == "-" {
        print!("{header}{body}");
    } else {
        let path = PathBuf::from(&output);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
            }
        }
        std::fs::write(&path, format!("{header}{body}"))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        println!(
            "wrote {} rows ({} codes) to {}; skipped {} lines",
            merged.len(),
            merged.code_count(),
            path.display(),
            skipped
        );
    }

    eprintln!(
        "note: imported data keeps its original licence; Miuni does not grant redistribution rights."
    );
    Ok(())
}

fn run_check(args: &[String]) -> Result<(), String> {
    let mut input: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--input" | "-i" => {
                index += 1;
                input = Some(args.get(index).cloned().ok_or("--input needs a path")?);
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    let input = input.ok_or("--input is required")?;
    let dictionary = Dictionary::load(&input).map_err(|error| error.to_string())?;
    println!(
        "{}: {} rows, {} codes, longest code = {}",
        input,
        dictionary.len(),
        dictionary.code_count(),
        dictionary.max_code_len()
    );
    Ok(())
}

fn collect_inputs(specs: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for spec in specs {
        let path = Path::new(spec);
        if path.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.is_file())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| !name.starts_with('.'))
                })
                .collect();
            entries.sort();
            if entries.is_empty() {
                return Err(format!("no files in {}", path.display()));
            }
            files.extend(entries);
        } else if path.is_file() {
            files.push(path.to_path_buf());
        } else {
            return Err(format!("not a file or directory: {}", path.display()));
        }
    }
    Ok(files)
}

fn run_user(args: &[String]) -> Result<(), String> {
    let mut root: Option<PathBuf> = None;
    let mut rest = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--dir" {
            index += 1;
            root = Some(PathBuf::from(args.get(index).ok_or("--dir needs a path")?));
        } else {
            rest.push(args[index].clone());
        }
        index += 1;
    }
    let root = root
        .or_else(UserDictStore::default_root)
        .ok_or("cannot determine the personal dictionary directory; pass --dir")?;
    let mut store = UserDictStore::load(&root);
    for warning in store.warnings() {
        eprintln!("warning: {warning}");
    }

    let Some(command) = rest.first().map(String::as_str) else {
        print_user_help();
        return Ok(());
    };
    match command {
        "create" => {
            let name = rest.get(1).ok_or("create needs a name")?;
            let language = option(&rest, "--language")
                .or_else(|| option(&rest, "-l"))
                .unwrap_or("zh");
            store
                .ensure(name, language)
                .map_err(|error| error.to_string())?;
            println!(
                "created personal dictionary {name:?} ({language}) in {}",
                root.display()
            );
        }
        "import" => {
            let name = rest.get(1).ok_or("import needs a name")?;
            let language = option(&rest, "--language")
                .or_else(|| option(&rest, "-l"))
                .unwrap_or("zh");
            let inputs = option_values(&rest, &["--input", "-i"]);
            if inputs.is_empty() {
                return Err("import needs at least one --input".to_owned());
            }
            let (format, filter) = resolve_user_format_filter(
                language,
                option(&rest, "--format").or_else(|| option(&rest, "-f")),
                option(&rest, "--filter"),
            )?;
            for input in inputs {
                store
                    .import(name, language, input, format, filter)
                    .map_err(|error| error.to_string())?;
            }
            println!("imported into personal dictionary {name:?} ({language})");
        }
        "list" => {
            if store.list().is_empty() {
                println!("no personal dictionaries in {}", root.display());
            }
            for dictionary in store.list() {
                println!(
                    "{}\t{}\t{} rows\t{}",
                    dictionary.meta.name,
                    dictionary.meta.language,
                    dictionary.dictionary.len(),
                    dictionary.dir.display()
                );
            }
        }
        "add" => {
            let name = rest.get(1).ok_or("add needs a dictionary name")?;
            let code = rest.get(2).ok_or("add needs a code")?;
            let surface = rest.get(3).ok_or("add needs a surface")?;
            let weight = option(&rest, "--weight")
                .map(|value| value.parse::<u64>())
                .transpose()
                .map_err(|_| "--weight needs a non-negative integer")?
                .unwrap_or(1);
            store
                .add(name, code, surface, weight)
                .map_err(|error| error.to_string())?;
            println!("added {surface:?} under {code:?} to {name:?}");
        }
        "remove" => {
            let name = rest.get(1).ok_or("remove needs a dictionary name")?;
            store.remove(name).map_err(|error| error.to_string())?;
            println!("removed personal dictionary {name:?}");
        }
        "rename" => {
            let old = rest.get(1).ok_or("rename needs the old name")?;
            let new = rest.get(2).ok_or("rename needs the new name")?;
            store.rename(old, new).map_err(|error| error.to_string())?;
            println!("renamed {old:?} to {new:?}");
        }
        "delete-word" | "delete" => {
            let name = rest.get(1).ok_or("delete needs a dictionary name")?;
            let surface = rest.get(2).ok_or("delete needs a surface")?;
            let removed = store
                .remove_surface_in(name, surface)
                .map_err(|error| error.to_string())?;
            println!("removed {removed} row(s) for {surface:?} from {name:?}");
        }
        "show" => {
            let name = rest.get(1).ok_or("show needs a dictionary name")?;
            let index = store
                .index_of(name)
                .ok_or_else(|| format!("no personal dictionary named {name:?}"))?;
            let dictionary = &store.list()[index];
            println!(
                "{} ({}) {} rows in {}",
                dictionary.meta.name,
                dictionary.meta.language,
                dictionary.dictionary.len(),
                dictionary.dir.display()
            );
            for (code, entries) in dictionary.dictionary.iter() {
                for entry in entries {
                    println!("{code}\t{}\t{}", entry.surface, entry.weight);
                }
            }
        }
        "--help" | "-h" | "help" => print_user_help(),
        other => return Err(format!("unknown user command: {other}")),
    }
    Ok(())
}

fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn option_values<'a>(args: &'a [String], names: &[&str]) -> Vec<&'a str> {
    let mut values = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if names.contains(&args[index].as_str()) {
            if let Some(value) = args.get(index + 1) {
                values.push(value.as_str());
                index += 1;
            }
        }
        index += 1;
    }
    values
}

fn resolve_user_format_filter(
    language: &str,
    format: Option<&str>,
    filter: Option<&str>,
) -> Result<(ImportFormat, ImportFilter), String> {
    // Personal word lists are usually already Miuni TSV; Rime/Mozc remain
    // available via an explicit --format.
    let format = match format {
        Some(name) => ImportFormat::parse(name).ok_or_else(|| format!("unknown format: {name}"))?,
        None => ImportFormat::GenericTsv,
    };
    let filter = match filter {
        Some(name) => ImportFilter::parse(name).ok_or_else(|| format!("unknown filter: {name}"))?,
        None => ImportFilter::default_for_language(language)
            .ok_or_else(|| format!("no default filter for language {language}; pass --filter"))?,
    };
    Ok((format, filter))
}

fn resolve_format_filter(
    language: &str,
    format: Option<&str>,
    filter: Option<&str>,
) -> Result<(ImportFormat, ImportFilter), String> {
    let format = match format {
        Some(name) => ImportFormat::parse(name).ok_or_else(|| format!("unknown format: {name}"))?,
        None => ImportFormat::default_for_language(language)
            .ok_or_else(|| format!("no default format for language {language}; pass --format"))?,
    };
    let filter = match filter {
        Some(name) => ImportFilter::parse(name).ok_or_else(|| format!("unknown filter: {name}"))?,
        None => ImportFilter::default_for_language(language)
            .ok_or_else(|| format!("no default filter for language {language}; pass --filter"))?,
    };
    Ok((format, filter))
}

fn print_user_help() {
    println!("usage: miuni-dict user [--dir PATH] <command>");
    println!();
    println!("commands:");
    println!("  create NAME [--language zh|ja]        create an empty named dictionary");
    println!("  import NAME --input PATH... [--language zh|ja] [--format F] [--filter F]");
    println!("  list                                  list dictionaries");
    println!("  add NAME CODE SURFACE [--weight N]    add one entry");
    println!("  delete NAME SURFACE                  remove one word from a dictionary");
    println!("  show NAME                             print all entries");
    println!("  rename OLD NEW                        rename a dictionary");
    println!("  remove NAME                           delete a dictionary");
    println!();
    println!("root: $MIUNI_USER_DICT_DIR, else $XDG_DATA_HOME/miuni/dicts,");
    println!("      else ~/.local/share/miuni/dicts");
}

fn print_help() {
    println!("usage: miuni-dict <import|check|user> [options]");
    println!();
    println!("import:");
    println!("  --input, -i PATH     source file or directory; repeatable");
    println!("  --output, -o PATH    destination TSV; use - for stdout");
    println!("  --language, -l zh|ja  selects default format and filter");
    println!("                        zh -> rime-style yaml + Chinese ideographs");
    println!("                        ja -> mozc + Japanese text");
    println!("  --format, -f FORMAT  rime | mozc | generic-tsv");
    println!("  --filter FILTER      chinese | japanese | none");
    println!();
    println!("check:");
    println!("  --input, -i PATH     validate an existing Miuni TSV");
    println!();
    println!("examples:");
    println!("  miuni-dict import -l zh -i zi.dict.yaml -o data/local/zh-wanxiang.tsv");
    println!("  miuni-dict import -l ja -i dictionary00.txt -o data/local/ja-mozc.tsv");
    println!("  miuni-dict import -l ja -i dictionary_oss/ -o data/local/ja-mozc.tsv");
    println!();
    println!("personal dictionaries:");
    println!("  miuni-dict user create 工作");
    println!("  miuni-dict user import 工作 -i my-words.tsv -l zh");
    println!("  miuni-dict user list");
    println!();
    println!("No data is downloaded. Imported dictionaries keep their original licence.");
}
