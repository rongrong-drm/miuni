//! Build the GTK resources for `miuni-settings`.
//!
//! Blueprint (`.blp`) is the source of truth. When `blueprint-compiler` is on
//! `PATH` (or `BLUEPRINT_COMPILER` points at it), every template is compiled
//! into `$OUT_DIR/ui`. Otherwise the checked-in output under
//! `resources/ui-prebuilt` is used, so a plain `cargo build` works on machines
//! without the compiler. CI always compiles from `.blp` and fails on drift.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    let resources = manifest.join("resources");
    let out_ui = out.join("ui");

    fs::create_dir_all(&out_ui).expect("create ui output dir");
    println!("cargo:rerun-if-env-changed=BLUEPRINT_COMPILER");
    println!("cargo:rerun-if-changed={}", resources.join("ui").display());

    let compiler =
        env::var("BLUEPRINT_COMPILER").unwrap_or_else(|_| "blueprint-compiler".to_owned());
    let compiler_available = Command::new(&compiler)
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);

    let mut ui_files = Vec::new();
    for entry in fs::read_dir(resources.join("ui"))
        .expect("resources/ui")
        .flatten()
    {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("blp") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let stem = path.file_stem().expect("file stem").to_string_lossy();
        let target = out_ui.join(format!("{stem}.ui"));
        if compiler_available {
            let status = Command::new(&compiler)
                .arg("compile")
                .arg(&path)
                .arg("--output")
                .arg(&target)
                .status()
                .unwrap_or_else(|error| panic!("failed to run {compiler}: {error}"));
            assert!(status.success(), "blueprint-compiler failed for {stem}.blp");
        } else {
            let prebuilt = resources.join("ui-prebuilt").join(format!("{stem}.ui"));
            fs::copy(&prebuilt, &target).unwrap_or_else(|error| {
                panic!(
                    "blueprint-compiler is unavailable and {} could not be used: {error}",
                    prebuilt.display()
                )
            });
        }
        ui_files.push(format!("{stem}.ui"));
    }
    ui_files.sort();

    copy_assets(&resources, &out);
    write_gresource_manifest(&out, &ui_files);

    let manifest_path = out.join("resources.gresource.xml");
    glib_build_tools::compile_resources(
        std::slice::from_ref(&out),
        &manifest_path.to_string_lossy(),
        "resources.gresource",
    );
}

fn copy_assets(resources: &Path, out: &Path) {
    let style = "style.css";
    println!("cargo:rerun-if-changed={}", resources.join(style).display());
    fs::copy(resources.join(style), out.join(style)).expect("copy resource");
    for (name, dir) in [
        ("io.github.miuni.Settings.desktop", "."),
        ("io.github.miuni.Settings.metainfo.xml", "."),
        (
            "icons/scalable/apps/io.github.miuni.Settings.svg",
            "icons/scalable/apps",
        ),
        (
            "icons/scalable/actions/io.github.miuni.Settings-symbolic.svg",
            "icons/scalable/actions",
        ),
    ] {
        let source = resources.join(name);
        println!("cargo:rerun-if-changed={}", source.display());
        let target = out
            .join(dir)
            .join(source.file_name().expect("resource file name"));
        fs::create_dir_all(target.parent().expect("resource parent")).expect("create icon dir");
        fs::copy(&source, &target).expect("copy resource");
    }
}

fn write_gresource_manifest(out: &Path, ui_files: &[String]) {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gresources>\n  <gresource prefix=\"/io/github/miuni/Settings\">\n",
    );
    for file in ui_files {
        xml.push_str(&format!("    <file alias=\"ui/{file}\">ui/{file}</file>\n"));
    }
    for file in [
        "style.css",
        "io.github.miuni.Settings.desktop",
        "io.github.miuni.Settings.metainfo.xml",
        "icons/scalable/apps/io.github.miuni.Settings.svg",
        "icons/scalable/actions/io.github.miuni.Settings-symbolic.svg",
    ] {
        xml.push_str(&format!("    <file alias=\"{file}\">{file}</file>\n"));
    }
    xml.push_str("  </gresource>\n</gresources>\n");
    fs::write(out.join("resources.gresource.xml"), xml).expect("write gresource xml");
}
