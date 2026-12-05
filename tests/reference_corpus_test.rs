//! References-conditioned heuristic pipeline runs.
//!
//! The local `references/` tree is intentionally gitignored and is not present
//! in CI. These tests therefore skip cleanly when it is absent, and otherwise
//! exercise the real Rust parser, semantic analyzer, heuristic renamer and
//! generator over the reference Lua sources and sampled parquet call sites.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use r4::nodes::Block;
use r4::rules::rename::heuristics::{rename_by_heuristics, HeuristicRenameReport};
use r4::semantic::SemanticModel;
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
const PARQUET_SAMPLE_PER_KIND: usize = 80;

/// Services verified against the audited closed Roblox engine catalog.
const REAL_SERVICES: &[&str] = &[
    "Players",
    "Debris",
    "Chat",
    "GuiService",
    "VRService",
    "IXPService",
    "ReplicatedStorage",
    "Workspace",
    "RunService",
    "UserInputService",
    "HttpService",
    "TweenService",
    "Lighting",
    "InsertService",
    "CoreGui",
    "ServerScriptService",
    "CollectionService",
    "ServerStorage",
    "CorePackages",
    "MarketplaceService",
    "TeleportService",
    "ContentProvider",
    "DataStoreService",
    "TextService",
    "ContextActionService",
    "ReplicatedFirst",
    "Selection",
    "Teams",
    "StarterPlayer",
    "SoundService",
    "TestService",
    "ChangeHistoryService",
    "PathfindingService",
    "PhysicsService",
    "ScriptContext",
    "BadgeService",
    "UserGameSettings",
    "StudioService",
    "TextChatService",
    "LocalizationService",
    "LogService",
    "MessagingService",
    "StarterPack",
    "ControllerService",
    "GroupService",
    "Stats",
    "VirtualUser",
    "JointsService",
    "NetworkServer",
    "SocialService",
    "NetworkClient",
    "AssetService",
    "HapticService",
    "GamePassService",
    "RobloxReplicatedStorage",
    "ScriptEditorService",
    "HttpRbxApiService",
    "Visit",
    "Geometry",
    "AvatarEditorService",
    "MemoryStoreService",
    "Studio",
    "FriendService",
    "PolicyService",
    "VirtualInputManager",
    "PointsService",
    "RbxAnalyticsService",
    "AnalyticsService",
    "PluginGuiService",
    "SharedTableRegistry",
    "ProximityPromptService",
    "VoiceChatService",
    "RenderSettings",
    "UserService",
    "KeyframeSequenceProvider",
    "NetworkSettings",
    "MaterialService",
    "GamepadService",
    "NotificationService",
    "PluginDebugService",
    "AppStorageService",
    "CoreScriptSyncService",
    "DraggerService",
    "WebSocketService",
    "TelemetryService",
    "SerializationService",
    "RobloxPluginGuiService",
];

const NOISY_SERVICES: &[&str] = &[
    "FakeService",
    "CharacterService",
    "MyService",
    "Service1",
    "HTTPservice",
    "WorkspaceService",
    "SomeOtherService",
];

/// Classes verified against the audited closed Roblox engine catalog.
const REAL_CLASSES: &[&str] = &[
    "Humanoid",
    "Tool",
    "Model",
    "PlayerGui",
    "Instance",
    "Plugin",
    "Folder",
    "ScreenGui",
    "Backpack",
    "BasePart",
    "Animator",
    "SpecialMesh",
    "UIGradient",
    "Part",
    "Shirt",
    "Weld",
    "TextLabel",
    "Pants",
    "Decal",
    "Animation",
    "Camera",
    "Workspace",
    "TextButton",
    "ModuleScript",
    "Attachment",
    "ClickDetector",
    "Sky",
    "ForceField",
    "AnimationController",
    "Atmosphere",
    "Sound",
    "Script",
    "RemoteFunction",
    "Accessory",
    "RemoteEvent",
    "UIStroke",
    "HumanoidDescription",
    "UIListLayout",
    "UICorner",
    "UIPadding",
    "BodyVelocity",
    "Frame",
    "BoolValue",
    "ImageLabel",
    "BillboardGui",
    "MeshPart",
    "Motor6D",
    "Configuration",
    "SurfaceGui",
    "Player",
    "ParticleEmitter",
    "BodyGyro",
    "ProximityPrompt",
    "GuiObject",
    "TextBox",
    "BodyPosition",
    "ScrollingFrame",
    "VehicleSeat",
    "SelectionBox",
    "ImageButton",
    "StringValue",
    "PointLight",
    "SpotLight",
    "LocalScript",
    "BlurEffect",
    "ObjectValue",
    "Clouds",
    "SurfaceLight",
    "BodyForce",
    "ColorCorrectionEffect",
    "UIGridLayout",
    "ViewportFrame",
    "UIScale",
    "NumberValue",
    "Texture",
    "DepthOfFieldEffect",
    "SpawnLocation",
    "HingeConstraint",
    "BallSocketConstraint",
    "CylinderMesh",
    "BaseScript",
    "Color3Value",
    "Highlight",
    "BloomEffect",
    "Seat",
    "Beam",
    "Motor",
    "UnionOperation",
    "ReplicatedStorage",
    "ValueBase",
    "SurfaceAppearance",
    "WeldConstraint",
    "IntValue",
    "BlockMesh",
    "Actor",
    "KeyframeSequence",
    "DataModel",
    "VectorForce",
    "SpringConstraint",
    "UIPageLayout",
    "UISizeConstraint",
    "LuaSourceContainer",
    "BindableEvent",
    "StarterPack",
    "Wire",
    "AudioEqualizer",
    "AudioDistortion",
    "UnreliableRemoteEvent",
    "ControllerManager",
    "PackageLink",
    "PrismaticConstraint",
    "WorldModel",
    "SoundGroup",
];

const NOISY_CLASSES: &[&str] = &[
    "FakeClass",
    "NexusContainer",
    "Human",
    "Ancestor",
    "HumanoidRootPart",
];

const JUNK_NAMES: &[&str] = &[
    "tmp",
    "val",
    "obj",
    "idx",
    "btn",
    "cfg",
    "plr",
    "hum",
    "controler",
    "CFG",
];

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

#[derive(Clone, Debug)]
struct CallSample {
    kind: String,
    value: String,
}

fn sample_parquet_calls(root: &Path) -> Vec<CallSample> {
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
patterns = [
    ("service", re.compile(r'(?:GetService|FindService)\s*\(?\s*["\']([A-Za-z][A-Za-z0-9_]*)["\']')),
    ("class", re.compile(r'(?:FindFirstChildOfClass|FindFirstAncestorOfClass|FindFirstChildWhichIsA|FindFirstAncestorWhichIsA)\s*\(?\s*["\']([A-Za-z][A-Za-z0-9_]*)["\']')),
    ("child", re.compile(r'(?:FindFirstChild|WaitForChild|FindFirstAncestor)\s*\(?\s*["\']([A-Za-z0-9 _.\-]{1,64})["\']')),
    ("attribute", re.compile(r'GetAttribute\s*\(?\s*["\']([A-Za-z0-9 _.\-]{1,64})["\']')),
    ("require", re.compile(r'require\s*\(?\s*["\']([A-Za-z0-9_@./\-]{1,96})["\']')),
    ("property", re.compile(r'\b[A-Za-z_][A-Za-z0-9_]*\.([A-Z][A-Za-z0-9_]{2,40})\b')),
    ("callback", re.compile(r'\.([A-Z][A-Za-z0-9_]*)\s*:\s*(?:Connect|Once)\s*\(\s*function\s*\(([^)]*)\)')),
]
seen = set()
counts = {kind: 0 for kind, _ in patterns}
for filename, column in specs:
    path = os.path.join(root, filename)
    if not os.path.exists(path):
        continue
    parquet = pq.ParquetFile(path)
    for batch in parquet.iter_batches(batch_size=4096, columns=[column]):
        for text in batch.column(0).to_pylist():
            if not text:
                continue
            for kind, pattern in patterns:
                if counts[kind] >= limit:
                    continue
                for match in pattern.finditer(text):
                    if kind == "callback":
                        params = match.group(2)
                        arity = len([p for p in params.split(",") if p.strip()])
                        value = "%s:%d" % (match.group(1), arity)
                    else:
                        value = match.group(1)
                    if any(ch in value for ch in "\t\n\r"):
                        continue
                    key = (kind, value)
                    if key in seen:
                        continue
                    seen.add(key)
                    counts[kind] += 1
                    print("%s\t%s" % (kind, value))
                    if counts[kind] >= limit:
                        break
"#;

    let output = Command::new(python.as_str())
        .arg("-c")
        .arg(script)
        .arg(root)
        .arg(PARQUET_SAMPLE_PER_KIND.to_string())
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

    let mut samples = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((kind, value)) = line.split_once('\t') else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        samples.push(CallSample {
            kind: kind.to_owned(),
            value: value.to_owned(),
        });
    }
    samples
}

fn analyze_and_rename(code: &str) -> (Block, SemanticModel, HeuristicRenameReport) {
    let (mut block, model) = Parser::default()
        .luau()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"));
    let report = rename_by_heuristics(&mut block, &model)
        .unwrap_or_else(|error| panic!("heuristic renaming failed for `{code}`: {error}"));
    (block, model, report)
}

fn renamed_target(code: &str) -> Option<String> {
    let (_, _, report) = analyze_and_rename(code);
    report
        .renames
        .iter()
        .find(|rename| rename.old_name == "a")
        .map(|rename| rename.new_name.clone())
}

fn is_bare_package(value: &str) -> bool {
    if value.starts_with("@self") {
        return false;
    }
    if value.starts_with('@') {
        return true;
    }
    let parts: Vec<&str> = value
        .split(|character| character == '/' || character == '.')
        .filter(|part| !part.is_empty())
        .collect();
    parts.len() == 1
        && !matches!(
            parts[0],
            "." | ".." | "script" | "game" | "workspace" | "Workspace"
        )
        && !REAL_SERVICES.contains(&parts[0])
}

fn callback_case(event: &str, arity: usize) -> Option<(String, &'static str)> {
    let (receiver, expected) = match (event, arity) {
        ("PlayerAdded", 1) | ("PlayerRemoving", 1) => (
            "local Players = game:GetService(\"Players\")\nPlayers",
            "player",
        ),
        ("CharacterAdded", 1) | ("CharacterRemoving", 1) => {
            ("local player: Player = nil\nplayer", "character")
        }
        ("Heartbeat", 1)
        | ("RenderStepped", 1)
        | ("PreSimulation", 1)
        | ("PostSimulation", 1)
        | ("PreRender", 1) => (
            "local RunService = game:GetService(\"RunService\")\nRunService",
            "deltaTime",
        ),
        ("Stepped", 1) | ("Stepped", 2) => (
            "local RunService = game:GetService(\"RunService\")\nRunService",
            "time",
        ),
        ("InputBegan", 1) | ("InputEnded", 1) | ("InputChanged", 1) => (
            "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService",
            "input",
        ),
        ("Touched", 1) | ("TouchEnded", 1) => ("local part: Part = nil\npart", "hit"),
        ("HealthChanged", 1) => ("local humanoid: Humanoid = nil\nhumanoid", "health"),
        ("StateChanged", 2) => ("local humanoid: Humanoid = nil\nhumanoid", "oldState"),
        ("OnServerEvent", arity) if arity >= 1 => {
            ("local remote: RemoteEvent = nil\nremote", "player")
        }
        ("OnServerInvoke", arity) if arity >= 1 => {
            ("local remote: RemoteFunction = nil\nremote", "player")
        }
        ("Chatted", 1) | ("Chatted", 2) => ("local player: Player = nil\nplayer", "message"),
        ("Triggered", 2) => (
            "local command: TextChatCommand = nil\ncommand",
            "textSource",
        ),
        ("Triggered", 1) => ("local prompt: ProximityPrompt = nil\nprompt", "player"),
        ("MessageReceived", 1) | ("SendingMessage", 1) => (
            "local TextChatService = game:GetService(\"TextChatService\")\nTextChatService",
            "textChatMessage",
        ),
        _ => return None,
    };
    let parameters = (0..arity)
        .map(|index| format!("p{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let code =
        format!("{receiver}.{event}:Connect(function({parameters}) print({parameters}) end)");
    Some((code, expected))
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

    let mut samples = sample_parquet_calls(&root);
    if samples.is_empty() {
        eprintln!(
            "skipping reference parquet corpus: no call sites were sampled (is pyarrow available?)"
        );
        return;
    }
    samples.extend(
        [
            ("service", "FakeService"),
            ("service", "CharacterService"),
            ("class", "FakeClass"),
            ("class", "NexusContainer"),
            ("child", "tmp"),
            ("child", "val"),
            ("attribute", "CFG"),
            ("attribute", "plr"),
            ("require", "react"),
            ("require", "ffi"),
            ("require", "@jsdotlua/react"),
        ]
        .into_iter()
        .map(|(kind, value)| CallSample {
            kind: kind.to_owned(),
            value: value.to_owned(),
        }),
    );

    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    for sample in &samples {
        let entry = stats.entry(sample.kind.clone()).or_insert((0, 0));
        entry.1 += 1;
        match sample.kind.as_str() {
            "service" => {
                let code = format!("local a = game:GetService(\"{}\")", sample.value);
                let renamed = renamed_target(&code);
                if REAL_SERVICES.contains(&sample.value.as_str()) {
                    assert_eq!(
                        renamed.as_deref(),
                        Some(sample.value.as_str()),
                        "real service `{}` must rename exactly",
                        sample.value
                    );
                    entry.0 += 1;
                } else if NOISY_SERVICES.contains(&sample.value.as_str()) {
                    assert_eq!(
                        renamed, None,
                        "noisy service `{}` must fail closed",
                        sample.value
                    );
                }
            }
            "class" => {
                let code = format!(
                    "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"{}\")",
                    sample.value
                );
                let renamed = renamed_target(&code);
                if REAL_CLASSES.contains(&sample.value.as_str()) {
                    assert!(
                        renamed.is_some(),
                        "real class `{}` must produce an exact candidate",
                        sample.value
                    );
                    entry.0 += 1;
                } else if NOISY_CLASSES.contains(&sample.value.as_str()) {
                    assert_eq!(
                        renamed, None,
                        "noisy class `{}` must fail closed",
                        sample.value
                    );
                }
            }
            "child" | "attribute" => {
                let method = if sample.kind == "child" {
                    "FindFirstChild"
                } else {
                    "GetAttribute"
                };
                let code = format!(
                    "local model: Model = nil\nlocal a = model:{method}(\"{}\")",
                    sample.value
                );
                let renamed = renamed_target(&code);
                if JUNK_NAMES.contains(&sample.value.as_str()) {
                    assert_eq!(
                        renamed, None,
                        "junk {} `{}` must fail closed",
                        sample.kind, sample.value
                    );
                }
                if let Some(name) = renamed {
                    assert!(
                        !name.is_empty()
                            && name
                                .chars()
                                .all(|character| character.is_ascii_alphanumeric()
                                    || character == '_')
                            && !name
                                .bytes()
                                .next()
                                .is_some_and(|byte| byte.is_ascii_digit()),
                        "`{}` produced an invalid identifier `{name}`",
                        sample.value
                    );
                    entry.0 += 1;
                }
            }
            "require" => {
                let code = format!("local a = require(\"{}\")", sample.value);
                let renamed = renamed_target(&code);
                if is_bare_package(&sample.value) {
                    assert_eq!(
                        renamed, None,
                        "bare third-party package `{}` must fail closed",
                        sample.value
                    );
                } else if renamed.is_some() {
                    entry.0 += 1;
                }
            }
            "property" => {
                let code = format!(
                    "local model: Model = nil\nlocal source = model:FindFirstChild(\"Humanoid\")\nlocal a = source.{}",
                    sample.value
                );
                if let Some(name) = renamed_target(&code) {
                    assert!(
                        name.starts_with("humanoid") && name.len() > "humanoid".len(),
                        "property `{}` produced `{name}`",
                        sample.value
                    );
                    entry.0 += 1;
                }
            }
            "callback" => {
                let Some((event, arity)) = sample.value.rsplit_once(':') else {
                    continue;
                };
                let Ok(arity) = arity.parse::<usize>() else {
                    continue;
                };
                if let Some((code, expected)) = callback_case(event, arity) {
                    let (_, _, report) = analyze_and_rename(&code);
                    assert!(
                        report
                            .renames
                            .iter()
                            .any(|rename| rename.new_name == expected),
                        "callback `{event}` arity {arity} did not rename to `{expected}`: {report:?}"
                    );
                    entry.0 += 1;
                }
            }
            _ => {}
        }
    }

    assert!(
        stats.values().any(|(renamed, _)| *renamed > 0),
        "no sampled call site exercised a rename"
    );
    eprintln!("reference parquet corpus: sampled/renamed call sites:");
    let mut stats: Vec<_> = stats.into_iter().collect();
    stats.sort();
    for (kind, (renamed, total)) in stats {
        eprintln!("  {kind}: {renamed}/{total}");
    }
}
