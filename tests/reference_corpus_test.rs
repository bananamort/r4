//! References-conditioned heuristic pipeline runs.
//!
//! The local `references/` tree is intentionally gitignored and is not present
//! in CI. These tests therefore skip cleanly when it is absent, and otherwise
//! exercise the real Rust parser, semantic analyzer, heuristic renamer and
//! generator over the reference Lua sources and sampled parquet identifiers.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::rules::rename::heuristics::rename_by_heuristics;
use r4::{Dialect, Parser};

const DIALECTS: [Dialect; 6] = [
    Dialect::Lua51,
    Dialect::Lua52,
    Dialect::Lua53,
    Dialect::Lua54,
    Dialect::LuaJit,
    Dialect::Luau,
];

/// Keep the reference-source test fast; the two large benchmark files are
/// covered by the parquet sample instead.
const MAX_SOURCE_BYTES: u64 = 1_000_000;
const PARQUET_SAMPLE_PER_CORPUS: usize = 300;

fn references_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("references")
}

/// Collects stable Lua sources; fuzzer and lexer-regression fixtures are
/// excluded because they are deliberately malformed inputs, not corpus
/// programs.
fn collect_lua_files(root: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(std::ffi::OsStr::to_str);
        if matches!(name, Some("fuzzed_test_cases" | "spaces_and_comments.lua")) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_lua_files(&path, files);
        } else if file_type.is_file()
            && path.extension().and_then(std::ffi::OsStr::to_str) == Some("lua")
        {
            files.push(path);
        }
    }
}

fn run_source_file(path: &Path) {
    let source = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read `{}`: {error}", path.display()));
    let mut parsed = false;

    for dialect in DIALECTS {
        let Ok((mut block, model)) = Parser::default().dialect(dialect).parse_analyzed(&source)
        else {
            continue;
        };
        parsed = true;

        rename_by_heuristics(&mut block, &model).unwrap_or_else(|error| {
            panic!(
                "heuristic renaming failed for `{}` as {}: {error}",
                path.display(),
                dialect.as_str()
            )
        });
    }

    if !parsed {
        eprintln!(
            "reference source `{}` is not valid in any supported dialect; skipping",
            path.display()
        );
    }
}

#[test]
fn reference_source_corpus_runs_through_heuristic_pipeline() {
    let root = references_root();
    if !root.is_dir() {
        eprintln!("skipping reference source corpus: `references/` is absent");
        return;
    }

    let mut files = Vec::new();
    collect_lua_files(&root.join("darklua-0.19.0"), &mut files);
    collect_lua_files(&root.join("Loretta-0.2.14-nightly.26"), &mut files);
    files.sort();

    let mut processed = 0_usize;
    let mut skipped_large = 0_usize;
    for path in files {
        let metadata = fs::metadata(&path)
            .unwrap_or_else(|error| panic!("failed to stat `{}`: {error}", path.display()));
        if metadata.len() > MAX_SOURCE_BYTES {
            skipped_large += 1;
            eprintln!(
                "skipping large reference source `{}` ({} bytes)",
                path.display(),
                metadata.len()
            );
            continue;
        }
        run_source_file(&path);
        processed += 1;
    }

    assert!(
        processed > 0,
        "no reference Lua source was processed even though `references/` exists"
    );
    eprintln!(
        "reference source corpus: processed {processed} files, skipped {skipped_large} large files"
    );
}

fn sample_parquet_identifiers(root: &Path) -> Vec<String> {
    let python = std::env::var("PYTHON").unwrap_or_else(|_| "python3".to_owned());
    let script = r#"
import os
import re
import sys

try:
    import pyarrow.parquet as pq
except Exception:
    sys.exit(0)

root = sys.argv[1]
limit = int(sys.argv[2])
specs = [
    ("the-luau-stack.parquet", "file_content"),
    ("roblox-luau-corpus.parquet", "text"),
    ("the-stack-dedup-lua.parquet", "content"),
]
seen = set()
for filename, column in specs:
    path = os.path.join(root, filename)
    if not os.path.exists(path):
        continue
    parquet = pq.ParquetFile(path)
    found = 0
    for batch in parquet.iter_batches(batch_size=4096, columns=[column]):
        for text in batch.column(0).to_pylist():
            if not text:
                continue
            for match in re.finditer(r"\b[A-Za-z_][A-Za-z0-9_]{2,63}\b", text):
                name = match.group(0)
                if name in seen:
                    continue
                seen.add(name)
                print(name)
                found += 1
                if found >= limit:
                    break
            if found >= limit:
                break
        if found >= limit:
            break
"#;

    let output = Command::new(python.as_str())
        .arg("-c")
        .arg(script)
        .arg(root)
        .arg(PARQUET_SAMPLE_PER_CORPUS.to_string())
        .output();
    let Ok(output) = output else {
        eprintln!("skipping parquet corpus: failed to run `{python}`");
        return Vec::new();
    };
    if !output.status.success() {
        eprintln!(
            "skipping parquet corpus: `{python}` exited with {}",
            output.status
        );
        return Vec::new();
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn reference_parquet_corpus_runs_through_heuristic_pipeline() {
    let root = references_root();
    if !root.is_dir() {
        eprintln!("skipping reference parquet corpus: `references/` is absent");
        return;
    }
    for filename in [
        "the-luau-stack.parquet",
        "roblox-luau-corpus.parquet",
        "the-stack-dedup-lua.parquet",
    ] {
        if !root.join(filename).is_file() {
            eprintln!("skipping reference parquet corpus: `{filename}` is absent");
            return;
        }
    }

    let mut names = sample_parquet_identifiers(&root);
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        eprintln!("skipping reference parquet corpus: no identifiers were sampled");
        return;
    }

    for name in &names {
        let code = format!(
            "local model = workspace\nlocal a = model:FindFirstChild(\"{name}\")\nreturn model, a"
        );
        let (mut block, model) = Parser::default()
            .luau()
            .parse_analyzed(&code)
            .unwrap_or_else(|error| panic!("failed to analyze sampled name `{name}`: {error}"));
        rename_by_heuristics(&mut block, &model)
            .unwrap_or_else(|error| panic!("heuristic renaming failed for `{name}`: {error}"));
        let mut generator = ReadableLuaGenerator::default();
        generator.write_block(&block);
        let output = generator.into_string();
        Parser::default()
            .luau()
            .parse(&output)
            .unwrap_or_else(|error| {
                panic!("generated code for `{name}` is invalid: {error}\n{output}")
            });
    }

    eprintln!(
        "reference parquet corpus: processed {} sampled identifiers",
        names.len()
    );
}
