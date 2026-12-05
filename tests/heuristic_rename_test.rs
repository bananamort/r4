//! Behavioral coverage for the heuristic naming pass.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::{Block, Identifier, Statement};
use r4::rules::rename::heuristics::{
    preview_symbol_by_heuristics, preview_symbol_by_heuristics_with_options, rename_by_heuristics,
    rename_by_heuristics_with_options, rename_symbol_by_heuristics,
    rename_symbol_by_heuristics_with_options, ConflictPolicy, CustomHeuristicRule,
    HeuristicRenameError, HeuristicRenameOptions, NamingStyle,
};
use r4::rules::rename::variables::rename_symbol;
use r4::semantic::{SemanticModel, SymbolId, SymbolKind};
use r4::{Dialect, Parser};

fn analyze(code: &str) -> (Block, SemanticModel) {
    Parser::default()
        .luau()
        .parse_analyzed(code)
        .unwrap_or_else(|error| panic!("failed to analyze `{code}`: {error}"))
}

fn parse_unanalyzed(code: &str) -> Block {
    Parser::default()
        .luau()
        .parse(code)
        .unwrap_or_else(|error| panic!("failed to parse `{code}`: {error}"))
}

fn generate(block: &Block) -> String {
    let mut generator = ReadableLuaGenerator::default();
    generator.write_block(block);
    generator.into_string()
}

fn local_symbol(model: &SemanticModel, name: &str) -> SymbolId {
    model
        .symbols
        .iter()
        .find(|symbol| symbol.kind == SymbolKind::Local && symbol.name == name)
        .unwrap_or_else(|| panic!("no local named `{name}`"))
        .id
}

fn rename(code: &str) -> (String, usize) {
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics(&mut block, &model)
        .unwrap_or_else(|error| panic!("heuristic rename failed for `{code}`: {error}"));
    (generate(&block), report.len())
}

#[test]
fn rules_one_through_ten_cover_the_documented_patterns() {
    let cases: &[(&str, &str)] = &[
        // Rule 1: services, aliases, FindService and string-call syntax.
        (
            "local a = game:GetService(\"Players\")",
            "local Players = game:GetService",
        ),
        (
            "local g = game\nlocal a = g:GetService(\"Players\")",
            "local Players = g:GetService",
        ),
        (
            "local a = game:FindService(\"TweenService\")",
            "local TweenService = game:FindService",
        ),
        (
            "local a = game:GetService(\"VRService\")",
            "local VRService = game:GetService",
        ),
        (
            "local a = game:GetService(\"IXPService\")",
            "local IXPService = game:GetService",
        ),
        (
            "local a = game:GetService \"Players\"",
            "local Players = game:GetService",
        ),
        // Rule 2: named child and ancestor lookups.
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Left Arm\", true)",
            "local leftArm = model:FindFirstChild",
        ),
        (
            "local char: Model = nil\nlocal a = char:WaitForChild(\"Humanoid\" .. \"RootPart\", 5)",
            "local humanoidRootPart = char:WaitForChild",
        ),
        (
            "local part: Part = nil\nlocal a = part:FindFirstAncestor(\"Gun\")",
            "local gun = part:FindFirstAncestor",
        ),
        // Rule 3: class lookups.
        (
            "local char: Model = nil\nlocal a = char:FindFirstChildOfClass(\"Humanoid\")",
            "local humanoid = char:FindFirstChildOfClass",
        ),
        (
            "local hit: Part = nil\nlocal a = hit:FindFirstAncestorWhichIsA(\"Model\")",
            "local model = hit:FindFirstAncestorWhichIsA",
        ),
        // Rule 4: attributes.
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"MaxHealth\")",
            "local maxHealth = char:GetAttribute",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"ID\")",
            "local id = char:GetAttribute",
        ),
        // Rule 5: require stems, including module styles.
        (
            "local a = require(script.Parent.InventoryManager)",
            "local InventoryManager = require",
        ),
        (
            "local a = require(ReplicatedStorage.Shared.Config.LevelSystemConfig)",
            "local LevelSystemConfig = require",
        ),
        (
            "local a = require(\"./utils/math_helpers\")",
            "local math_helpers = require",
        ),
        (
            "local a = require(\"@self/Modules/Registry\")",
            "local Registry = require",
        ),
        (
            "local a = require(\"./helpers/init\")",
            "local helpers = require",
        ),
        // Rule 6: singletons, getters and iterator roles.
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players.LocalPlayer",
            "local localPlayer = Players.LocalPlayer",
        ),
        (
            "local player: Player = nil\nlocal a = player.Character",
            "local character = player.Character",
        ),
        (
            "local char: Model = nil\nlocal a = char.Humanoid",
            "local humanoid = char.Humanoid",
        ),
        (
            "local a = workspace.CurrentCamera",
            "local camera = workspace.CurrentCamera",
        ),
        (
            "local player: Player = nil\nlocal a = player:GetMouse()",
            "local mouse = player:GetMouse()",
        ),
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayers()",
            "local players = Players:GetPlayers()",
        ),
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetPlayerFromCharacter(char)",
            "local player = Players:GetPlayerFromCharacter",
        ),
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players:GetUserIdFromNameAsync(name)",
            "local userId = Players:GetUserIdFromNameAsync",
        ),
        (
            "local DataStoreService = game:GetService(\"DataStoreService\")\nlocal a = DataStoreService:GetDataStore(\"PlayerData\")",
            "local dataStore = DataStoreService:GetDataStore",
        ),
        (
            "local a = workspace:GetPartBoundsInBox(cf, size, params)",
            "local partsInBox = workspace:GetPartBoundsInBox",
        ),
        (
            "local a = workspace:Raycast(origin, direction, params)",
            "local raycastResult = workspace:Raycast",
        ),
        (
            "local instance: Instance = nil\nlocal a = instance:GetFullName()",
            "local fullName = instance:GetFullName",
        ),
        (
            "local CollectionService = game:GetService(\"CollectionService\")\nlocal a = CollectionService:GetTags(instance)",
            "local tags = CollectionService:GetTags",
        ),
        (
            "local Players = game:GetService(\"Players\")\nfor _, a in Players:GetPlayers() do print(a) end",
            "for _, player in Players:GetPlayers()",
        ),
        (
            "local Players = game:GetService(\"Players\")\nfor _, a in pairs(Players:GetPlayers()) do print(a) end",
            "for _, player in pairs(Players:GetPlayers())",
        ),
        (
            "local Players = game:GetService(\"Players\")\nfor _, a in Players:GetChildren() do print(a) end",
            "for _, player in Players:GetChildren()",
        ),
        (
            "local CollectionService = game:GetService(\"CollectionService\")\nfor _, a in CollectionService:GetTags(instance) do print(a) end",
            "for _, tag in CollectionService:GetTags",
        ),
        // Rule 7: stdlib aliases, before compound properties.
        ("local a = math.floor", "local floor = math.floor"),
        ("local a = table.insert", "local insert = table.insert"),
        ("local a = string.format", "local format = string.format"),
        ("local a = task.wait", "local wait = task.wait"),
        ("local a = bit32.band", "local band = bit32.band"),
        ("local a = vector.zero", "local zero = vector.zero"),
        // Rule 8: typed compound properties.
        (
            "local humanoid: Humanoid = nil\nlocal a = humanoid.Health",
            "local humanoidHealth = humanoid.Health",
        ),
        (
            "local humanoid: Humanoid = nil\nlocal a = humanoid.WalkSpeed",
            "local humanoidWalkSpeed = humanoid.WalkSpeed",
        ),
        (
            "local camera: Camera = nil\nlocal a = camera.CFrame",
            "local cameraCFrame = camera.CFrame",
        ),
        (
            "local part: Part = nil\nlocal a = part.Position",
            "local partPosition = part.Position",
        ),
        // Rule 9: fixed-signature callbacks.
        (
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local player: Player = nil\nplayer.CharacterAdded:Connect(function(a) print(a) end)",
            "function(character)",
        ),
        (
            "local RunService = game:GetService(\"RunService\")\nRunService.Heartbeat:Connect(function(a) print(a) end)",
            "function(deltaTime)",
        ),
        (
            "local RunService = game:GetService(\"RunService\")\nRunService.Stepped:Connect(function(a, b) print(a, b) end)",
            "function(time, deltaTime)",
        ),
        (
            "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.InputBegan:Connect(function(a, b) print(a, b) end)",
            "function(input, gameProcessed)",
        ),
        (
            "local part: Part = nil\npart.Touched:Connect(function(a) print(a) end)",
            "function(hit)",
        ),
        (
            "local humanoid: Humanoid = nil\nhumanoid.StateChanged:Connect(function(a, b) print(a, b) end)",
            "function(oldState, newState)",
        ),
        (
            "local command: TextChatCommand = nil\ncommand.Triggered:Connect(function(a, b) print(a, b) end)",
            "function(textSource, message)",
        ),
        (
            "local prompt: ProximityPrompt = nil\nprompt.Triggered:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local TextChatService = game:GetService(\"TextChatService\")\nTextChatService.MessageReceived:Connect(function(a) print(a) end)",
            "function(textChatMessage)",
        ),
        (
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService.ProcessReceipt = function(a) return a end",
            "function(receiptInfo)",
        ),
        (
            "local remote: RemoteEvent = nil\nremote.OnServerEvent:Connect(function(a, item, qty) print(a, item, qty) end)",
            "function(player, item, qty)",
        ),
        (
            "local ContextActionService = game:GetService(\"ContextActionService\")\nContextActionService:BindAction(\"x\", function(a, b, c) print(a, b, c) end, false)",
            "actionName,",
        ),
        // Rule 10: agreeing `or` fallback chains.
        (
            "local player: Player = nil\nlocal a = player.Character or player.CharacterAdded:Wait()",
            "local character = player.Character or",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Map\") or model:WaitForChild(\"Map\")",
            "local map = model:FindFirstChild",
        ),
        (
            "local char: Model = nil\nlocal a = char:FindFirstChildOfClass(\"Humanoid\") or char:WaitForChild(\"Humanoid\")",
            "local humanoid = char:FindFirstChildOfClass",
        ),
    ];

    for (code, expected) in cases {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn left_hand_side_names_are_never_judged() {
    let (output, _) = rename("local DumbAssVariable = game:GetService(\"Players\")");
    assert!(
        output.contains("local Players = game:GetService"),
        "{output}"
    );
    assert!(!output.contains("DumbAssVariable"), "{output}");
}

#[test]
fn exclusions_one_through_sixteen_stay_unchanged() {
    let cases: &[(&str, &str)] = &[
        // 1. Generic loops.
        (
            "for slotIndex, itemData in pairs(bag) do print(slotIndex, itemData) end",
            "for slotIndex, itemData",
        ),
        // 2. Instance.new.
        ("local hitbox = Instance.new(\"Part\")", "local hitbox ="),
        // 3. Clone.
        ("local effect = effectTemplate:Clone()", "local effect ="),
        // 4. TweenService:Create.
        (
            "local TweenService = game:GetService(\"TweenService\")\nlocal fadeOut = TweenService:Create(ui, info, goal)",
            "local fadeOut =",
        ),
        // 5. OOP constructors and constructor-like standard-library members.
        ("local topMaid = Maid.new()", "local topMaid ="),
        ("local a = ffi.new", "local a ="),
        ("local a = buffer.create", "local a ="),
        ("local a = table.clone", "local a ="),
        // 6. Value constructors.
        ("local spawnOffset = Vector3.new(0, 5, 0)", "local spawnOffset ="),
        // 7. Type annotations alone.
        (
            "local origin: Vector3 = getOrigin()",
            "local origin: Vector3 =",
        ),
        // 8. Untyped fields and UI appearance.
        ("local New = Fusion.New", "local New ="),
        ("local Package = script.Parent", "local Package ="),
        ("local lastTarget = self.Target", "local lastTarget ="),
        (
            "local button: Frame = nil\nlocal color = button.BackgroundColor3",
            "local color =",
        ),
        (
            "local label: TextLabel = nil\nlocal text = label.Text",
            "local text =",
        ),
        (
            "local humanoid: Humanoid = nil\nlocal parent = humanoid.Parent",
            "local parent =",
        ),
        // 9. Generic collection getters, tags and ChildAdded.
        (
            "local enemiesFolder: Folder = nil\nlocal enemies = enemiesFolder:GetChildren()",
            "local enemies =",
        ),
        (
            "local model: Model = nil\nfor _, node in model:GetDescendants() do print(node) end",
            "for _, node in",
        ),
        (
            "local CollectionService = game:GetService(\"CollectionService\")\nfor _, car in CollectionService:GetTagged(\"Vehicle\") do print(car) end",
            "for _, car in",
        ),
        (
            "local rooms: Folder = nil\nrooms.ChildAdded:Connect(function(room) print(room) end)",
            "function(room)",
        ),
        // 10-12. Excluded getters and events.
        (
            "local hit = workspace:FindPartOnRay(ray)",
            "local hit =",
        ),
        (
            "local connection = humanoid:GetPropertyChangedSignal(\"Health\")",
            "local connection =",
        ),
        (
            "local healthValue: IntValue = nil\nhealthValue.Changed:Connect(function(value) print(value) end)",
            "function(value)",
        ),
        (
            "local command = nil\ncommand.Triggered:Connect(function(a) print(a) end)",
            "function(a)",
        ),
        // 13. PromptProductPurchaseFinished has a numeric first argument.
        (
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService.PromptProductPurchaseFinished:Connect(function(userId, productId, wasPurchased) print(userId, productId, wasPurchased) end)",
            "userId,",
        ),
        // 14. Pointer-coordinate callbacks.
        (
            "local button: TextButton = nil\nbutton.MouseEnter:Connect(function(x, y) print(x, y) end)",
            "function(x, y)",
        ),
        // 15. Forward declarations.
        (
            "local connection\nconnection = game:GetService(\"RunService\").Heartbeat:Connect(function() end)",
            "local connection",
        ),
        // 16. `_` placeholders and strings rejected by the sanitizer.
        (
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded:Connect(function(_) end)",
            "function(_)",
        ),
        ("local a = require(\"123Part\")", "local a ="),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"_KNoClip\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"__sb_source\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"SCP-079_1\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"v2\")",
            "local a =",
        ),
        ("local a = io.open", "local a ="),
        ("local a = bit.band", "local a ="),
        ("local a = game:GetService(\"FakeService\")", "local a ="),
        ("local a = math.health", "local a ="),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"tmp\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"val\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"obj\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"idx\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"btn\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"CFG\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"XY\")",
            "local a =",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"XYZ\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:WaitForChild(\"ReactFiber.new\")",
            "local a =",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"123Part\")",
            "local a =",
        ),
        (
            "local a = self:GetService(\"CharacterService\")",
            "local a =",
        ),
        (
            "local a = game:GetService(\"HttpService\"):JSONDecode(req.Body)",
            "local a =",
        ),
        (
            "local a = require(script.Parent):WaitForChild(\"Types\")",
            "local a =",
        ),
        ("local a = require(script.Parent)", "local a ="),
        ("local a = require(\"./init\")", "local a ="),
        ("local a = require(\"react\")", "local a ="),
        ("local a = require(\"@jsdotlua/react\")", "local a ="),
    ];

    for (code, unchanged) in cases {
        let (output, _) = rename(code);
        assert!(
            output.contains(unchanged),
            "`{code}` was unexpectedly renamed:\n{output}"
        );
    }
}

#[test]
fn single_variable_iterator_keys_stay_untouched() {
    for code in [
        "local Players = game:GetService(\"Players\")\nfor k in Players:GetPlayers() do print(k) end",
        "local Players = game:GetService(\"Players\")\nfor k, v in Players:GetPlayers() do print(k, v) end",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must not rename the key:\n{output}");
        assert!(
            output.contains("for k") && output.contains("Players:GetPlayers()"),
            "{output}"
        );
    }
}

#[test]
fn rule_eight_uses_finalized_receiver_names() {
    let code = "local boss = 1\nlocal source = workspace:FindFirstChild(\"Boss\")\nlocal x = source.Health\nprint(boss, source, x)";

    let (mut block, model) = analyze(code);
    rename_by_heuristics(&mut block, &model).expect("auto-suffix rename");
    let output = generate(&block);
    assert!(
        output.contains("local boss_2 = workspace:FindFirstChild"),
        "{output}"
    );
    assert!(output.contains("local x = boss_2.Health"), "{output}");
    assert!(!output.contains("bossHealth"), "{output}");

    let options = HeuristicRenameOptions {
        conflict_policy: ConflictPolicy::Skip,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze(code);
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("skip rename");
    let output = generate(&block);
    assert!(
        output.contains("local source = workspace:FindFirstChild"),
        "{output}"
    );
    assert!(
        output.contains("local sourceHealth = source.Health"),
        "{output}"
    );
    assert!(!output.contains("bossHealth"), "{output}");

    let (block, model) = analyze(code);
    let x = local_symbol(&model, "x");
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, x).expect("finalized preview"),
        Some("sourceHealth".to_owned())
    );

    let (mut block, model) = analyze(code);
    let x = local_symbol(&model, "x");
    rename_symbol_by_heuristics(&mut block, &model, x)
        .expect("finalized single rename")
        .expect("x is covered");
    let output = generate(&block);
    assert!(
        output.contains("local sourceHealth = source.Health"),
        "{output}"
    );
    assert!(!output.contains("bossHealth"), "{output}");
}

#[test]
fn conflicting_names_follow_the_configured_policy() {
    let code =
        "local Players = 1\nlocal source = game:GetService(\"Players\")\nprint(Players, source)";

    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics(&mut block, &model).expect("auto suffix must succeed");
    assert_eq!(report.len(), 1);
    assert_eq!(report.renames[0].old_name, "source");
    assert_eq!(report.renames[0].new_name, "Players_2");
    let output = generate(&block);
    assert!(
        output.contains("local Players_2 = game:GetService"),
        "{output}"
    );

    let options = HeuristicRenameOptions {
        conflict_policy: ConflictPolicy::Skip,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("skip policy must not fail");
    assert!(report.is_empty());
    assert!(generate(&block).contains("local source = game:GetService"));

    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::CamelCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze(
        "local players = 1\nlocal source = game:GetService(\"Players\")\nprint(players, source)",
    );
    rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("camel-case conflict must resolve");
    let output = generate(&block);
    assert!(
        output.contains("local players_2 = game:GetService"),
        "{output}"
    );
}

#[test]
fn reserved_names_are_avoided_with_suffix_or_skipped() {
    let code = "local source = game:GetService(\"Players\")";
    let options = HeuristicRenameOptions {
        reserved_names: vec!["Players".to_owned()],
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze(code);
    rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("reserved names may be suffixed");
    assert!(generate(&block).contains("local Players_2 = game:GetService"));

    let options = HeuristicRenameOptions {
        reserved_names: vec!["Players".to_owned()],
        conflict_policy: ConflictPolicy::Skip,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("reserved skip must not fail");
    assert!(report.is_empty());
    assert!(generate(&block).contains("local source = game:GetService"));
}

#[test]
fn naming_styles_and_module_styles_are_configurable() {
    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze("local a = game:GetService(\"TweenService\")");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("snake service");
    assert!(generate(&block).contains("local tween_service = game:GetService"));

    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::PascalCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze("local humanoid: Humanoid = nil\nlocal a = humanoid.Health");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("pascal property");
    assert!(generate(&block).contains("local HumanoidHealth = humanoid.Health"));

    let options = HeuristicRenameOptions {
        module_style: NamingStyle::PascalCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze("local a = require(\"./utils/math_helpers\")");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("pascal module");
    assert!(generate(&block).contains("local MathHelpers = require"));

    let options = HeuristicRenameOptions {
        module_style: NamingStyle::CamelCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze("local a = require(\"./utils/math_helpers\")");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("camel module");
    assert!(generate(&block).contains("local mathHelpers = require"));
}

#[test]
fn preserve_keeps_mixed_separator_module_names() {
    for (code, expected) in [
        (
            "local a = require(\"./Inventory_v2\")",
            "local Inventory_v2 = require",
        ),
        (
            "local a = require(\"./myModule_helper\")",
            "local myModule_helper = require",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn dotted_require_names_respect_module_style() {
    let options = HeuristicRenameOptions {
        module_style: NamingStyle::CamelCase,
        ..HeuristicRenameOptions::default()
    };
    for (path, expected) in [
        ("./foo.bar", "fooBar"),
        ("./foo.v2", "fooV2"),
        ("./player.server.luau", "player"),
        ("./hud.client.luau", "hud"),
        ("telescope.builtin", "builtin"),
        ("cjson.safe", "safe"),
        ("socket.http", "http"),
    ] {
        let code = format!("local a = require(\"{path}\")");
        let (mut block, model) = analyze(&code);
        rename_by_heuristics_with_options(&mut block, &model, &options)
            .unwrap_or_else(|error| panic!("`{code}` must rename: {error}"));
        let output = generate(&block);
        assert!(
            output.contains(&format!("local {expected} = require")),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn custom_rules_take_precedence_and_still_format_safely() {
    let options = HeuristicRenameOptions {
        custom_rules: vec![
            CustomHeuristicRule::new("Compute", "custom value").with_receiver("math"),
            CustomHeuristicRule::new("Request", "network result"),
        ],
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) =
        analyze("local a = math.Compute\nlocal b = service:Request()\nprint(a, b)");
    rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("custom rules must apply");
    let output = generate(&block);
    assert!(
        output.contains("local customValue = math.Compute"),
        "{output}"
    );
    assert!(
        output.contains("local networkResult = service:Request()"),
        "{output}"
    );

    let options = HeuristicRenameOptions {
        custom_rules: vec![CustomHeuristicRule::new("Compute", "_bad")],
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) = analyze("local a = service:Compute()");
    let report = rename_by_heuristics_with_options(&mut block, &model, &options)
        .expect("invalid custom names are skipped");
    assert!(report.is_empty());
    assert!(generate(&block).contains("local a = service:Compute()"));
}

#[test]
fn whole_file_report_tracks_each_rename_and_skips_no_ops() {
    let code = r#"
        local v1 = game:GetService("Players")
        local v2 = v1.LocalPlayer
        local v3 = v2.Character
        local v4 = v3.Humanoid
        local v5 = v4.Health
        return v1, v2, v3, v4, v5
    "#;
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics(&mut block, &model).expect("whole file must rename");
    assert_eq!(report.len(), 5);
    assert_eq!(report.count(), report.len());
    assert!(report.renames.iter().any(|rename| rename.old_name == "v1"));
    assert!(report.renames.iter().any(|rename| rename.old_name == "v5"));
    let output = generate(&block);
    assert!(
        output.contains("local Players = game:GetService"),
        "{output}"
    );
    assert!(
        output.contains("local localPlayer = Players.LocalPlayer"),
        "{output}"
    );
    assert!(
        output.contains("local character = localPlayer.Character"),
        "{output}"
    );
    assert!(
        output.contains("local humanoid = character.Humanoid"),
        "{output}"
    );
    assert!(
        output.contains("local humanoidHealth = humanoid.Health"),
        "{output}"
    );
}

#[test]
fn single_symbol_entry_points_preview_and_rename_only_the_target() {
    let code = "local a = math.floor\nlocal b = string.format\nprint(a, b)";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    let b = local_symbol(&model, "b");

    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, a).expect("preview"),
        Some("floor".to_owned())
    );
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, b).expect("preview"),
        Some("format".to_owned())
    );

    let renamed = rename_symbol_by_heuristics(&mut block, &model, a)
        .expect("single rename")
        .expect("a is covered");
    assert_eq!(renamed, "floor");
    let output = generate(&block);
    assert!(output.contains("local floor = math.floor"), "{output}");
    assert!(output.contains("local b = string.format"), "{output}");
    assert!(output.contains("print(floor, b)"), "{output}");

    let (mut block, model) = analyze("local x = 1");
    let x = local_symbol(&model, "x");
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, x).expect("uncovered preview"),
        None
    );
    assert_eq!(
        rename_symbol_by_heuristics(&mut block, &model, x).expect("uncovered rename"),
        None
    );
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, SymbolId(9_999)).expect_err("unknown"),
        HeuristicRenameError::UnknownSymbol
    );
}

#[test]
fn single_symbol_renames_avoid_capture_and_spurious_suffixes() {
    let capture = "local floor = math.abs\nlocal value = math.floor\nprint(floor, value)";
    let (mut block, model) = analyze(capture);
    let value = local_symbol(&model, "value");
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, value).expect("capture preview"),
        Some("floor_2".to_owned())
    );
    let renamed = rename_symbol_by_heuristics(&mut block, &model, value)
        .expect("capture rename")
        .expect("value is covered");
    assert_eq!(renamed, "floor_2");
    let output = generate(&block);
    assert!(output.contains("local floor = math.abs"), "{output}");
    assert!(output.contains("local floor_2 = math.floor"), "{output}");
    assert!(output.contains("print(floor, floor_2)"), "{output}");

    let competing = "local first = math.floor\nlocal value = math.floor\nprint(first, value)";
    let (mut block, model) = analyze(competing);
    let value = local_symbol(&model, "value");
    assert_eq!(
        preview_symbol_by_heuristics(&block, &model, value).expect("competing preview"),
        Some("floor".to_owned())
    );
    let renamed = rename_symbol_by_heuristics(&mut block, &model, value)
        .expect("competing rename")
        .expect("value is covered");
    assert_eq!(renamed, "floor");
    let output = generate(&block);
    assert!(output.contains("local first = math.floor"), "{output}");
    assert!(output.contains("local floor = math.floor"), "{output}");
    assert!(!output.contains("floor_2"), "{output}");

    let (mut block, model) = analyze(competing);
    let report = rename_by_heuristics(&mut block, &model).expect("whole-file competing names");
    assert!(report
        .renames
        .iter()
        .any(|rename| rename.new_name == "floor_2"));
}

#[test]
fn rule_eight_skips_placeholder_and_dirty_receivers() {
    let cases = [
        "local obj: Instance = nil\nlocal a = obj.Position",
        "local inst: Instance = nil\nlocal a = inst.Size",
        "local data: Instance = nil\nlocal a = data.Size",
        "local value: Humanoid = nil\nlocal a = value.Health",
        "local v12: Humanoid = nil\nlocal a = v12.Health",
        "local boss_2: Humanoid = nil\nlocal a = boss_2.Health",
        "local x: Humanoid = nil\nlocal a = x.Health",
        "local L_16_forvar2: Humanoid = nil\nlocal a = L_16_forvar2.Health",
    ];

    for code in cases {
        let (output, _) = rename(code);
        assert!(
            output.contains("local a ="),
            "`{code}` should not rename the target:\n{output}"
        );
    }
}

#[test]
fn unbound_identifiers_fail_fast_on_noop_uncovered_and_preview_paths() {
    let (_, model) = analyze("local x = 1");
    let x = local_symbol(&model, "x");

    let mut unbound = parse_unanalyzed("local x = 1");
    let error = rename_by_heuristics(&mut unbound, &model).expect_err("uncovered whole-file call");
    assert_eq!(
        error,
        HeuristicRenameError::UnresolvedIdentifier {
            name: "x".to_owned()
        }
    );
    assert_eq!(error.code(), "heuristic-renaming/unresolved-identifier");

    let unbound = parse_unanalyzed("local x = 1");
    let error = preview_symbol_by_heuristics(&unbound, &model, x).expect_err("uncovered preview");
    assert_eq!(
        error,
        HeuristicRenameError::UnresolvedIdentifier {
            name: "x".to_owned()
        }
    );

    let mut unbound = parse_unanalyzed("local x = 1");
    let error = rename_symbol_by_heuristics(&mut unbound, &model, x)
        .expect_err("uncovered single-symbol rename");
    assert_eq!(
        error,
        HeuristicRenameError::UnresolvedIdentifier {
            name: "x".to_owned()
        }
    );

    let (_, model) = analyze("local Players = game:GetService(\"Players\")");
    let mut unbound = parse_unanalyzed("local Players = game:GetService(\"Players\")");
    let error = rename_by_heuristics(&mut unbound, &model).expect_err("no-op whole-file call");
    assert_eq!(
        error,
        HeuristicRenameError::UnresolvedIdentifier {
            name: "Players".to_owned()
        }
    );
}

#[test]
fn symbol_targeted_options_and_errors_are_stable() {
    let code = "local a = game:GetService(\"Players\")";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicRenameOptions::default()
    };
    assert_eq!(
        preview_symbol_by_heuristics_with_options(&block, &model, a, &options)
            .expect("preview with options"),
        Some("players".to_owned())
    );
    assert_eq!(
        rename_symbol_by_heuristics_with_options(&mut block, &model, a, &options)
            .expect("rename with options"),
        Some("players".to_owned())
    );
    assert!(generate(&block).contains("local players = game:GetService"));

    let error =
        preview_symbol_by_heuristics(&block, &model, SymbolId(9_999)).expect_err("unknown symbol");
    assert_eq!(error.code(), "heuristic-renaming/unknown-symbol");
    assert_eq!(error.to_string(), "the symbol is not in the model");
}

#[test]
fn contextual_binding_keywords_are_rejected_not_suffixed() {
    for keyword in ["read", "write", "typeof"] {
        let code = format!("local x = require(\"./{keyword}\")\nreturn x");
        let (mut block, model) = analyze(&code);

        let report = rename_by_heuristics(&mut block, &model)
            .unwrap_or_else(|error| panic!("`{keyword}` must fail closed cleanly: {error}"));
        assert!(
            report.is_empty(),
            "`{keyword}` must not be used as a binding target: {report:?}"
        );

        let output = generate(&block);
        assert!(
            output.contains("local x = require"),
            "unexpected output for `{keyword}`: {output}"
        );
        assert!(
            !output.contains(&format!("{keyword}_2")),
            "the keyword must be rejected, not suffixed: {output}"
        );
    }
}

#[test]
fn remaining_contextual_keywords_are_safe_binding_targets_in_luau_round_trips() {
    let code = r#"
        local Namespace = {}
        Namespace = {}
        type Alias = { Namespace.Foo }
        local function f(value: Namespace.Foo): Namespace.Foo
            return value
        end
        Namespace.Foo = 1
        Namespace()
        while Namespace.Foo > 0 do
            Namespace.Foo -= 1
        end
        return Alias, f, Namespace.Foo
    "#;

    for keyword in ["type", "export", "declare", "continue"] {
        let (mut block, model) = analyze(code);
        let namespace = local_symbol(&model, "Namespace");

        rename_symbol(&mut block, &model, namespace, keyword)
            .unwrap_or_else(|error| panic!("`{keyword}` must remain a safe binding: {error}"));

        let output = generate(&block);
        assert!(
            output.contains(&format!("{keyword}.Foo")),
            "`{keyword}` was not used as the namespace: {output}"
        );
        analyze(&output);
    }
}

#[test]
fn stale_function_name_bases_are_rejected_by_heuristics_before_mutation() {
    let (mut block, model) = analyze(
        "local a = game:GetService(\"Players\")\nlocal t = {}\nfunction t.compute() return 1 end\nreturn a, t",
    );
    let function = block
        .iter_mut_statements()
        .find_map(|statement| match statement {
            Statement::Function(function) => Some(function),
            _ => None,
        })
        .expect("the function statement must exist");
    function
        .mutate_function_name()
        .set_name(Identifier::new("missing"));
    let original = block.clone();

    let error = rename_by_heuristics(&mut block, &model)
        .expect_err("the unbound function-name base must be rejected");
    assert_eq!(
        error,
        HeuristicRenameError::UnresolvedIdentifier {
            name: "missing".to_owned()
        }
    );
    assert_eq!(
        block, original,
        "heuristic validation must fail before mutation"
    );
}

#[test]
fn or_chains_keep_receiver_metadata_for_finalized_names() {
    let code = r#"
        local source = workspace:FindFirstChild("Humanoid")
        local a = source.Health or source.Health
        return source, a
    "#;
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics(&mut block, &model).expect("chain rename must succeed");
    assert_eq!(report.len(), 2, "{report:?}");
    let output = generate(&block);
    assert!(
        output.contains("local humanoid = workspace:FindFirstChild"),
        "{output}"
    );
    assert!(
        output.contains("local humanoidHealth = humanoid.Health or humanoid.Health"),
        "{output}"
    );

    let code = r#"
        local source = workspace:FindFirstChild("Humanoid")
        local a = source.Health or source.MaxHealth
        return source, a
    "#;
    let (mut block, model) = analyze(code);
    let report = rename_by_heuristics(&mut block, &model).expect("disagreeing chain is skipped");
    assert_eq!(
        report.len(),
        1,
        "only the receiver may be renamed: {report:?}"
    );
    let output = generate(&block);
    assert!(
        output.contains("local a = humanoid.Health or humanoid.MaxHealth"),
        "{output}"
    );
    assert!(!output.contains("humanoidMaxHealth"), "{output}");
}

#[test]
fn current_camera_is_limited_to_workspace_and_viewport_frames() {
    for (code, expected) in [
        (
            "local a = workspace.CurrentCamera",
            "local camera = workspace.CurrentCamera",
        ),
        (
            "local viewport: ViewportFrame = nil\nlocal a = viewport.CurrentCamera",
            "local camera = viewport.CurrentCamera",
        ),
        (
            "local Workspace = game:GetService(\"Workspace\")\nlocal a = Workspace.CurrentCamera",
            "local camera = Workspace.CurrentCamera",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    let (output, _) = rename("local thing = nil\nlocal a = thing.CurrentCamera");
    assert!(
        output.contains("local a = thing.CurrentCamera"),
        "an untyped receiver must not prove a camera:\n{output}"
    );

    let code = r#"
        local part: Part = nil
        local a = part.CurrentCamera
        local b = a:GetFullName()
        return a, b
    "#;
    let (output, _) = rename(code);
    assert!(
        !output.contains("local camera = part.CurrentCamera"),
        "a part does not own CurrentCamera:\n{output}"
    );
    assert!(
        output.contains("local b = partCurrentCamera:GetFullName()"),
        "the false camera inference must not chain into a getter:\n{output}"
    );
    assert!(!output.contains("fullName"), "{output}");

    let code = r#"
        local viewport: ViewportFrame = nil
        local a = viewport.CurrentCamera
        local b = a:GetFullName()
        return a, b
    "#;
    let (output, count) = rename(code);
    assert_eq!(count, 2, "{output}");
    assert!(
        output.contains("local camera = viewport.CurrentCamera"),
        "{output}"
    );
    assert!(
        output.contains("local fullName = camera:GetFullName()"),
        "{output}"
    );
}

#[test]
fn qualified_type_namespaces_do_not_imply_roblox_classes() {
    let (output, count) = rename(
        "local Module = {}\nlocal player: Module.Player = nil\nlocal a = player.Character\nreturn Module, a",
    );
    assert_eq!(
        count, 0,
        "a qualified type namespace must not prove a Roblox class:\n{output}"
    );
    assert!(output.contains("local a = player.Character"), "{output}");

    let (output, count) = rename("local player: Player = nil\nlocal a = player.Character");
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local character = player.Character"),
        "{output}"
    );
}

#[test]
fn callback_receivers_require_tracked_instances() {
    for (code, expected) in [
        (
            "local command: TextChatCommand = nil\ncommand.Triggered:Connect(function(a, b) print(a, b) end)",
            "function(textSource, message)",
        ),
        (
            "local prompt: ProximityPrompt = nil\nprompt.Triggered:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local part: Part = nil\npart.TouchEnded:Connect(function(a) print(a) end)",
            "function(hit)",
        ),
        (
            "local model: Model = nil\nlocal part = model:WaitForChild(\"Part\")\npart.TouchEnded:Connect(function(a) print(a) end)",
            "function(hit)",
        ),
        (
            "local model: Model = nil\nlocal hitbox = model:WaitForChild(\"Hitbox\")\nhitbox.TouchEnded:Connect(function(a) print(a) end)",
            "function(hit)",
        ),
        (
            "local remote: RemoteEvent = nil\nremote.OnServerEvent:Connect(function(a, item) print(a, item) end)",
            "function(player, item)",
        ),
        (
            "local parent: Instance = nil\nlocal remote = parent:WaitForChild(\"RemoteEvent\")\nremote.OnServerEvent:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local parent: Instance = nil\nlocal buyItem = parent:WaitForChild(\"BuyItem\")\nbuyItem.OnServerEvent:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local remote: UnreliableRemoteEvent = nil\nremote.OnServerEvent:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local remoteFunction: RemoteFunction = nil\nremoteFunction.OnServerInvoke = function(a, item) return a, item end",
            "function(player, item)",
        ),
        (
            "local parent: Instance = nil\nlocal buyItem = parent:WaitForChild(\"BuyItem\")\nbuyItem.OnServerInvoke = function(a) return a end",
            "function(player)",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    for code in [
        "local command = nil\ncommand.Triggered:Connect(function(a, b) print(a, b) end)",
        "local part = nil\npart.TouchEnded:Connect(function(a) print(a) end)",
        "local remote = nil\nremote.OnServerEvent:Connect(function(a) print(a) end)",
        "local bus = {}\nbus.OnServerEvent:Connect(function(a) print(a) end)",
        "local bus = {}\nbus.OnServerInvoke = function(a) return a end",
        "local parent = {}\nlocal hitbox = parent:WaitForChild(\"Hitbox\")\nhitbox.TouchEnded:Connect(function(a) print(a) end)",
    ] {
        let (output, count) = rename(code);
        assert_eq!(
            count, 0,
            "an unproven receiver must not match a callback spec:\n{output}"
        );
        assert!(output.contains("function(a"), "{output}");
    }
}

#[test]
fn stdlib_scalar_constants_are_not_function_aliases() {
    for code in [
        "local a = math.huge",
        "local a = math.pi",
        "local a = math.maxinteger",
        "local a = math.mininteger",
        "local a = math.nan",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must stay a constant:\n{output}");
        assert!(output.contains("local a = math."), "{output}");
    }

    for code in [
        "local a = ffi.new",
        "local a = buffer.create",
        "local a = table.clone",
        "local a = vector.init",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must stay a constructor:\n{output}");
        assert!(output.contains("local a ="), "{output}");
    }

    for (code, expected) in [
        ("local a = math.floor", "local floor = math.floor"),
        ("local a = vector.zero", "local zero = vector.zero"),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn compound_names_collapse_overlapping_boundaries() {
    let (output, count) =
        rename("local selectable: Part = nil\nlocal a = selectable.SelectableButton");
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local selectableButton = selectable.SelectableButton"),
        "{output}"
    );

    let code = r#"
        local Players = game:GetService("Players")
        local localPlayer = Players.LocalPlayer
        local a = localPlayer.PlayerScripts
        return localPlayer, a
    "#;
    let (output, count) = rename(code);
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local localPlayerScripts = localPlayer.PlayerScripts"),
        "{output}"
    );

    let code = r#"
        local mazeGeneratorPlugin: Folder = nil
        local a = mazeGeneratorPlugin.Plugin
        return mazeGeneratorPlugin, a
    "#;
    let (output, count) = rename(code);
    assert_eq!(
        count, 0,
        "a property fully consumed by the overlap adds no new name:\n{output}"
    );
    assert!(
        output.contains("local a = mazeGeneratorPlugin.Plugin"),
        "{output}"
    );
    assert!(!output.contains("mazeGeneratorPlugin_2"), "{output}");
    assert!(!output.contains("mazeGeneratorPluginPlugin"), "{output}");

    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::Preserve,
        ..HeuristicRenameOptions::default()
    };
    for (property, conventional, preserved) in [
        ("PlayerScripts", "myPlayerScripts", "my_player_Scripts"),
        ("WalkSpeed", "myPlayerWalkSpeed", "my_player_WalkSpeed"),
    ] {
        let code = format!(
            "local my_player: Part = nil\nlocal a = my_player.{property}\nreturn my_player, a"
        );
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {conventional} = my_player.{property}")),
            "`{code}` did not use `{conventional}`:\n{output}"
        );

        let (mut block, model) = analyze(&code);
        rename_by_heuristics_with_options(&mut block, &model, &options)
            .expect("preserve compound rename must succeed");
        let output = generate(&block);
        assert!(
            output.contains(&format!("local {preserved} = my_player.{property}")),
            "`{code}` did not use `{preserved}`:\n{output}"
        );
        assert!(
            !output.contains(conventional),
            "`{code}` leaked the conventional name `{conventional}`:\n{output}"
        );
    }
}

#[test]
fn exact_receivers_and_engine_properties_bypass_the_open_lexicon() {
    for (code, expected) in [
        (
            "local a = workspace:FindFirstChildOfClass(\"BillboardGui\")\nlocal b = a.Adornee\nreturn a, b",
            "local billboardGuiAdornee = billboardGui.Adornee",
        ),
        (
            "local a = game:GetService(\"IXPService\")\nlocal b = a.XtpConfig\nreturn a, b",
            "local ixpServiceXtpConfig = IXPService.XtpConfig",
        ),
        (
            "local a = game:GetService(\"HapticService\")\nlocal b = a.VibrationEnabled\nreturn a, b",
            "local hapticServiceVibrationEnabled = HapticService.VibrationEnabled",
        ),
        (
            "local a = workspace:FindFirstChildOfClass(\"ProximityPrompt\")\nlocal b = a.MaxActivationDistance\nreturn a, b",
            "local proximityPromptMaxActivationDistance = proximityPrompt.MaxActivationDistance",
        ),
        (
            "local part: Part = nil\nlocal a = part.CastShadow",
            "local partCastShadow = part.CastShadow",
        ),
        (
            "local part: BasePart = nil\nlocal a = part.AssemblyLinearVelocity",
            "local partAssemblyLinearVelocity = part.AssemblyLinearVelocity",
        ),
        (
            "local humanoid: Humanoid = nil\nlocal a = humanoid.WalkSpeed",
            "local humanoidWalkSpeed = humanoid.WalkSpeed",
        ),
        (
            "local camera: Camera = nil\nlocal a = camera.CFrame",
            "local cameraCFrame = camera.CFrame",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    let (output, count) =
        rename("local QPlayer: Part = nil\nlocal a = QPlayer.Position\nreturn QPlayer, a");
    assert_eq!(
        count, 0,
        "an open-string receiver with an arbitrary single-letter prefix must not bypass the sanitizer:\n{output}"
    );
    assert!(output.contains("local a = QPlayer.Position"), "{output}");
}

#[test]
fn legacy_math_members_are_scoped_to_their_dialects() {
    for (dialect, member, expected) in [
        (Dialect::Lua51, "atan2", Some("atan2")),
        (Dialect::Lua51, "pow", Some("pow")),
        (Dialect::Lua54, "atan2", None),
        (Dialect::Lua54, "pow", None),
        (Dialect::Luau, "atan2", Some("atan2")),
        (Dialect::Luau, "pow", Some("pow")),
    ] {
        let code = format!("local a = math.{member}");
        let (mut block, model) = Parser::default()
            .dialect(dialect)
            .parse_analyzed(&code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze as {dialect:?}: {error}"));
        let report = rename_by_heuristics(&mut block, &model)
            .unwrap_or_else(|error| panic!("`{code}` must rename as {dialect:?}: {error}"));
        let renamed = report
            .renames
            .iter()
            .find(|rename| rename.old_name == "a")
            .map(|rename| rename.new_name.as_str());
        assert_eq!(renamed, expected, "`{code}` as {dialect:?}");
    }
}

#[test]
fn mined_reference_examples_have_expected_exact_and_open_outcomes() {
    let services = [
        "ReplicatedStorage",
        "RunService",
        "UserInputService",
        "Debris",
        "HttpService",
        "StarterGui",
        "ServerScriptService",
        "CollectionService",
        "DataStoreService",
        "Lighting",
        "Chat",
        "MarketplaceService",
        "ContextActionService",
    ];
    for service in services {
        let code = format!("local a = game:GetService(\"{service}\")");
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {service} = game:GetService")),
            "`{code}` did not rename to `{service}`:\n{output}"
        );
    }

    for (class, expected) in [
        ("Tool", "tool"),
        ("Folder", "folder"),
        ("Backpack", "backpack"),
        ("PlayerGui", "playerGui"),
        ("ScreenGui", "screenGui"),
        ("Animator", "animator"),
        ("TextLabel", "textLabel"),
        ("Part", "part"),
        ("Shirt", "shirt"),
        ("SpecialMesh", "specialMesh"),
        ("Pants", "pants"),
        ("Animation", "animation"),
        ("Attachment", "attachment"),
        ("ModuleScript", "moduleScript"),
        ("Sky", "sky"),
        ("Frame", "frame"),
        ("UIListLayout", "uiListLayout"),
        ("ForceField", "forceField"),
        ("UICorner", "uiCorner"),
        ("UIStroke", "uiStroke"),
        ("Atmosphere", "atmosphere"),
        ("TextButton", "textButton"),
    ] {
        let code =
            format!("local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"{class}\")");
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = model:FindFirstChildOfClass")),
            "`{code}` did not rename to `{expected}`:\n{output}"
        );
    }

    for (child, expected) in [
        ("HumanoidRootPart", "humanoidRootPart"),
        ("Torso", "torso"),
        ("Head", "head"),
        ("Handle", "handle"),
        ("PlayerGui", "playerGui"),
        ("shared", "shared"),
        ("Types", "types"),
        ("Modules", "modules"),
    ] {
        let code = format!("local model: Model = nil\nlocal a = model:FindFirstChild(\"{child}\")");
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = model:FindFirstChild")),
            "`{code}` did not rename to `{expected}`:\n{output}"
        );
    }

    for (attribute, expected) in [
        ("ID", "id"),
        ("Enabled", "enabled"),
        ("WindDirection", "windDirection"),
        ("WindSpeed", "windSpeed"),
        ("state", "state"),
        ("action", "action"),
        ("Active", "active"),
        ("health", "health"),
    ] {
        let code =
            format!("local model: Model = nil\nlocal a = model:GetAttribute(\"{attribute}\")");
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = model:GetAttribute")),
            "`{code}` did not rename to `{expected}`:\n{output}"
        );
    }

    for (code, expected) in [
        (
            "local part: Part = nil\nlocal a = part.CanCollide",
            "local partCanCollide = part.CanCollide",
        ),
        (
            "local part: Part = nil\nlocal a = part.Material",
            "local partMaterial = part.Material",
        ),
        (
            "local camera: Camera = nil\nlocal a = camera.CFrame",
            "local cameraCFrame = camera.CFrame",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    for (member, expected) in [
        ("math.rad", "rad"),
        ("math.random", "random"),
        ("math.max", "max"),
        ("math.abs", "abs"),
        ("math.min", "min"),
        ("string.sub", "sub"),
        ("string.find", "find"),
        ("string.gsub", "gsub"),
        ("string.lower", "lower"),
        ("string.char", "char"),
        ("table.concat", "concat"),
        ("table.remove", "remove"),
        ("table.sort", "sort"),
        ("bit32.bor", "bor"),
        ("os.clock", "clock"),
    ] {
        let code = format!("local a = {member}");
        let (output, count) = rename(&code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = {member}")),
            "`{code}` did not rename to `{expected}`:\n{output}"
        );
    }
}

#[test]
fn mined_callback_events_are_named() {
    for (code, expected) in [
        (
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerRemoving:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.InputBegan:Connect(function(a) print(a) end)",
            "function(input)",
        ),
        (
            "local UserInputService = game:GetService(\"UserInputService\")\nUserInputService.InputEnded:Connect(function(a, b) print(a, b) end)",
            "function(input, gameProcessed)",
        ),
        (
            "local part: Part = nil\npart.Touched:Connect(function(a) print(a) end)",
            "function(hit)",
        ),
        (
            "local humanoid: Humanoid = nil\nhumanoid.HealthChanged:Connect(function(a) print(a) end)",
            "function(health)",
        ),
        (
            "local humanoid: Humanoid = nil\nhumanoid.StateChanged:Connect(function(a, b) print(a, b) end)",
            "function(oldState, newState)",
        ),
        (
            "local remote: RemoteEvent = nil\nremote.OnServerEvent:Connect(function(a, item) print(a, item) end)",
            "function(player, item)",
        ),
        (
            "local TextChatService = game:GetService(\"TextChatService\")\nTextChatService.MessageReceived:Connect(function(a) print(a) end)",
            "function(textChatMessage)",
        ),
        (
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nMarketplaceService.ProcessReceipt = function(a) return a end",
            "function(receiptInfo)",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn sanitizer_keeps_real_names_across_dialects() {
    let accepted: &[(&str, &str)] = &[
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"MaxHealth\")",
            "local maxHealth = char:GetAttribute",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"HumanoidRootPart\")",
            "local humanoidRootPart = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"NoClip\")",
            "local noClip = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Chassis Tune\")",
            "local chassisTune = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"[Inventory]\")",
            "local inventory = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"_PlayOnTouchedSound\")",
            "local playOnTouchedSound = model:FindFirstChild",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"1 - Equalizer\")",
            "local equalizer = char:GetAttribute",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"fromClient-\")",
            "local fromClient = char:GetAttribute",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")",
            "local maxHealth = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"POWERTYPE_HEALTH\")",
            "local powerTypeHealth = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Part2Mesh\")",
            "local part2Mesh = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"V2Engine\")",
            "local v2Engine = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"FindPartsInRegion3WithWhiteList\")",
            "local findPartsInRegion3WithWhiteList = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"utfbyte\")",
            "local utfByte = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"fromhex\")",
            "local fromHex = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"xoffset\")",
            "local xOffset = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"offsetx\")",
            "local offsetX = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"slowdown1\")",
            "local slowDown1 = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"uniqueID2\")",
            "local uniqueId2 = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"maxwidth\")",
            "local maxWidth = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"tabwidth\")",
            "local tabWidth = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"skyboxes\")",
            "local skyboxes = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"weekdays\")",
            "local weekdays = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"hitboxes\")",
            "local hitboxes = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"HITBOXES\")",
            "local hitboxes = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"XOFFSET\")",
            "local xOffset = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Facade_12\")",
            "local facade12 = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Decade_12\")",
            "local decade12 = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"ToolkitCI\")",
            "local toolkitCi = model:FindFirstChild",
        ),
    ];

    for (code, expected) in accepted {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::PascalCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) =
        analyze("local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("pascal split");
    assert!(generate(&block).contains("local MaxHealth = model:FindFirstChild"));

    let options = HeuristicRenameOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicRenameOptions::default()
    };
    let (mut block, model) =
        analyze("local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")");
    rename_by_heuristics_with_options(&mut block, &model, &options).expect("snake split");
    assert!(generate(&block).contains("local max_health = model:FindFirstChild"));

    for source in [
        "CFG",
        "tmp",
        "val",
        "obj",
        "idx",
        "btn",
        "XY",
        "XYZ",
        "AK-47",
        "BTYPE_FIXED_HUFFMAN",
        "invSqrt",
        "msWidth",
        "fromTryFn",
        "SubmitBtn",
        "GetCVar",
        "axisAsVec3",
        "newMagC0",
        "numhits",
        "avgpool",
        "strbyte",
        "foffset",
        "cmdArgs",
        "smImgOffset",
        "fpOffset",
        "ownedUGC",
        "fullGodFF",
        "OGCamCF",
        "SetNWBool",
        "DBMHudMap",
        "EulerHLLC",
        "HLLC",
        "ShowXRAYMap",
        "XRAY",
        "_KNoClip",
        "__sb_source",
        "SCP-079_1",
        "v2",
        "ReactFiber.new",
        "QPlayer",
        "KHealth",
        "Z4Part",
        "_Part_Q",
        "F_CustomAvatar",
        "my--player",
        "my__player",
        "max___health",
        "skyhat",
        "baggod",
        "goplay",
        "bor",
        "uid",
        "CFrame",
        "ffi",
        "LuaJIT",
        "luajit",
        "A-Chassis Tune",
    ] {
        let code = format!(
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"{source}\")\nreturn model, a"
        );
        let (output, count) = rename(&code);
        assert_eq!(
            count, 0,
            "rejected source `{source}` must not rename:\n{output}"
        );
        assert!(
            output.contains("local a = model:FindFirstChild"),
            "rejected source `{source}` changed the target:\n{output}"
        );
    }
}

#[test]
fn exact_open_string_and_none_contexts_are_distinct() {
    // Exact: a closed specification or audited catalog fixes the role and spelling.
    for (code, expected) in [
        (
            "local a = workspace.CurrentCamera",
            "local camera = workspace.CurrentCamera",
        ),
        (
            "local a = game:GetService(\"Debris\")",
            "local Debris = game:GetService",
        ),
        (
            "local a = game:GetService(\"VRService\")",
            "local VRService = game:GetService",
        ),
        (
            "local a = game:GetService(\"IXPService\")",
            "local IXPService = game:GetService",
        ),
        ("local a = game.Chat", "local Chat = game.Chat"),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"Humanoid\")",
            "local humanoid = model:FindFirstChildOfClass",
        ),
        (
            "local part: Part = nil\nlocal a = part:FindFirstAncestorWhichIsA(\"Model\")",
            "local model = part:FindFirstAncestorWhichIsA",
        ),
        (
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded:Connect(function(a) print(a) end)",
            "function(player)",
        ),
        (
            "local Players = game:GetService(\"Players\")\nfor _, a in Players:GetPlayers() do print(a) end",
            "for _, player in",
        ),
        ("local a = math.floor", "local floor = math.floor"),
        ("local a = table.insert", "local insert = table.insert"),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "exact context `{code}` must rename:\n{output}");
        assert!(
            output.contains(expected),
            "exact context `{code}` did not contain `{expected}`:\n{output}"
        );
    }

    // Open strings and paths: user text must earn acceptance from the lexicon.
    for (code, expected) in [
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"MaxHealth\")",
            "local maxHealth = model:FindFirstChild",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"HumanoidRootPart\")",
            "local humanoidRootPart = char:GetAttribute",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"[Inventory]\")",
            "local inventory = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"_PlayOnTouchedSound\")",
            "local playOnTouchedSound = model:FindFirstChild",
        ),
        (
            "local char: Model = nil\nlocal a = char:GetAttribute(\"1 - Equalizer\")",
            "local equalizer = char:GetAttribute",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")",
            "local maxHealth = model:FindFirstChild",
        ),
        (
            "local a = require(\"./utils/math_helpers\")",
            "local math_helpers = require",
        ),
        (
            "local a = require(\"telescope.builtin\")",
            "local builtin = require",
        ),
        ("local a = require(\"cjson.safe\")", "local safe = require"),
        (
            "local a = require(\"./foo.bar\")",
            "local foo_bar = require",
        ),
        ("local a = require(\"socket.http\")", "local http = require"),
        (
            "local a = require(\"./player.server.luau\")",
            "local player = require",
        ),
        (
            "local a = require(\"./hud.client.luau\")",
            "local hud = require",
        ),
        ("local a = require(\"./foo.v2\")", "local foo_v2 = require"),
        (
            "local a = require(\"./utils/init.luau\")",
            "local utils = require",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "open context `{code}` must rename:\n{output}");
        assert!(
            output.contains(expected),
            "open context `{code}` did not contain `{expected}`:\n{output}"
        );
    }

    // None: abbreviations, constants, constructors, unknown services/classes,
    // generic loops, ambiguous events, and third-party hosts all fail closed.
    for code in [
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"plr\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"hum\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"controler\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"tmp\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"val\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"obj\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"idx\")",
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"btn\")",
        "local char: Model = nil\nlocal a = char:GetAttribute(\"CFG\")",
        "local char: Model = nil\nlocal a = char:GetAttribute(\"XY\")",
        "local char: Model = nil\nlocal a = char:GetAttribute(\"XYZ\")",
        "local a = math.huge",
        "local a = math.health",
        "local a = game:GetService(\"FakeService\")",
        "local model: Model = nil\nlocal a = model:FindFirstChildOfClass(\"FakeClass\")",
        "local a = math.floor(value)",
        "local a = getOrigin()",
        "local a = ffi.new",
        "local a = buffer.create",
        "local a = table.clone",
        "local a = io.open",
        "local hitbox = Instance.new(\"Part\")",
        "for slotIndex, itemData in pairs(bag) do print(slotIndex, itemData) end",
        "local bus = {}\nbus.OnServerEvent:Connect(function(a) print(a) end)",
        "local a = require(\"react\")",
        "local a = require(\"ffi\")",
        "local a = require(\"telescope\")",
        "local a = require(\"@jsdotlua/react\")",
        "local a = self:GetService(\"CharacterService\")",
        "local a = game:GetService(\"HttpService\"):JSONDecode(req.Body)",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
        assert!(
            output.contains("local a =")
                || output.contains("local hitbox =")
                || output.contains("local bus =")
                || output.contains("for slotIndex")
        );
    }
}

#[test]
fn sanitizer_rejects_junk_extracted_from_sources() {
    let junk = [
        "faiwtlwexu",
        "asfgtqwafazfyiur",
        "qwertyuiop",
        "asdfghjkl",
        "zxcvbnm",
        "acb227",
        "deadbeef",
        "deadbeef01",
        "f0e1d2c3b4a5",
        "ab12cd34ef56",
        "c3f9a7b1d8e2",
        "lIl1IO0o",
        "cafe42",
        "dead01",
        "a3f9-b2c1",
        "9f86_d081",
        "FaiwtLwexu",
        "XkqzVmpq",
        "RealXQZV",
        "DataXQZVBar",
        "aBDataC",
        "dGVzdGluZzEyMw",
        "bkdfghpmtr",
        "IlIlIlIl",
        "lIIllIlI",
        "iLLLiLii",
        "OoOoOo",
        "SynapseXen_IlIiIliIIi",
        "passw0rd",
        "adm1n",
        "m0dul3",
        "aaaaaaaaaaaa",
        "abcabcabcabc",
        "testtesttest",
        "SomethingHellohellohello",
        "aGVsbG8gd29ybGQ",
        "аdmin",
        "<module>",
        "123Part",
        "_KNoClip",
        "__sb_source",
        "SCP-079_1",
        "L_16_forvar2",
        "ReactFiber.new",
        "xray",
        "XRAY",
        "theman",
        "btype",
        "AK-47",
        "BTYPE_FIXED_HUFFMAN",
        "newMagC0",
        "numhits",
        "avgpool",
        "strbyte",
        "foffset",
        "cmdArgs",
        "SubmitBtn",
        "ownedUGC",
        "fullGodFF",
        "OGCamCF",
        "SetNWBool",
        "DBMHudMap",
        "EulerHLLC",
        "HLLC",
        "ShowXRAYMap",
        "invSqrt",
        "msWidth",
        "fromTryFn",
        "axisAsVec3",
        "params",
        "MQ_Singleton",
        "YZ_RATIO",
        "plr",
        "hum",
        "controler",
        "CPPCLS",
        "SNDMSG",
        "LPCSTR",
        "luaL_newstate",
        "luaK",
        "TValue",
        "CallInfo",
        "GCObject",
        "lua_State",
        "cqueues",
        "coxpcall",
    ];

    for source in junk {
        let code = format!(
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"{source}\")\nreturn model, a"
        );
        let (output, count) = rename(&code);
        assert_eq!(
            count, 0,
            "junk source `{source}` must not rename:\n{output}"
        );
        assert!(
            output.contains("local a = model:FindFirstChild"),
            "junk source `{source}` changed the target:\n{output}"
        );
    }

    let long = "a".repeat(70);
    let code = format!(
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"{long}\")\nreturn model, a"
    );
    let (output, count) = rename(&code);
    assert_eq!(count, 0, "over-long source must not rename:\n{output}");
}

fn next_random(state: &mut u64) -> u64 {
    let mut value = *state;
    value ^= value >> 12;
    value ^= value << 25;
    value ^= value >> 27;
    *state = value;
    value.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

fn random_from(state: &mut u64, alphabet: &[u8], length: usize) -> String {
    (0..length)
        .map(|_| char::from(alphabet[next_random(state) as usize % alphabet.len()]))
        .collect()
}

fn random_letters(state: &mut u64, length: usize) -> String {
    random_from(state, b"bcdfghjklmnpqrstvwxyz", length)
}

#[test]
fn random_open_strings_never_produce_heuristic_renames() {
    let mut state = 0x0bad_c0de_dead_beef_u64;
    for length in 3..=5 {
        for _ in 0..100 {
            let candidate = random_from(&mut state, b"bqjvz", length);
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{candidate}\")\nreturn model, a"
            );
            let (output, count) = rename(&code);
            assert_eq!(
                count, 0,
                "random open string `{candidate}` renamed:\n{output}"
            );
        }
    }
    for length in 6..=16 {
        for _ in 0..100 {
            let candidate = random_letters(&mut state, length);
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{candidate}\")\nreturn model, a"
            );
            let (output, count) = rename(&code);
            assert_eq!(
                count, 0,
                "random open string `{candidate}` renamed:\n{output}"
            );

            let candidate = format!("9{}", random_letters(&mut state, length));
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{candidate}\")\nreturn model, a"
            );
            let (output, count) = rename(&code);
            assert_eq!(
                count, 0,
                "leading-digit open string `{candidate}` renamed:\n{output}"
            );
        }
    }
}

#[test]
fn names_that_already_match_are_no_ops() {
    let (mut block, model) = analyze("local Players = game:GetService(\"Players\")");
    let report = rename_by_heuristics(&mut block, &model).expect("no-op must succeed");
    assert!(report.is_empty());
    assert!(generate(&block).contains("local Players = game:GetService"));
}
