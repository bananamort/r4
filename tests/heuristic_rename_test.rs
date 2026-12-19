//! Behavioral coverage for the heuristic naming pass.

use r4::generator::{LuaGenerator, ReadableLuaGenerator};
use r4::nodes::{Block, Identifier, Statement};
use r4::rules::rename::heuristics::{
    suggest_names, suggest_names_with_options, suggest_symbol_name,
    suggest_symbol_name_with_options, CustomHeuristicRule, HeuristicError, HeuristicOptions,
    NamingStyle,
};
use r4::rules::rename::variables::{
    rename_symbol, rename_symbol_with_options, RenameOptions, RenameSymbolError,
};
use r4::semantic::{SemanticAnalyzer, SemanticModel, SymbolId, SymbolKind};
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

fn apply_suggestions_with_options(block: &mut Block, options: &HeuristicOptions) -> usize {
    let mut applied = 0_usize;
    loop {
        let model = SemanticAnalyzer::new()
            .with_dialect(Dialect::Luau)
            .analyze(block)
            .expect("re-analysis must succeed");
        let suggestions = suggest_names_with_options(block, &model, options)
            .expect("heuristic suggestion must succeed");
        let Some(_) = suggestions.into_iter().find(|suggestion| {
            rename_symbol(block, &model, suggestion.symbol, &suggestion.suggested_name).is_ok()
        }) else {
            break;
        };
        applied += 1;
    }
    applied
}

fn rename_with_options(code: &str, options: &HeuristicOptions) -> (String, usize) {
    let mut block = parse_unanalyzed(code);
    let count = apply_suggestions_with_options(&mut block, options);
    (generate(&block), count)
}

fn rename(code: &str) -> (String, usize) {
    rename_with_options(code, &HeuristicOptions::default())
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
            "local Players = game:GetService",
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
        // Rule 6: singletons, getters and iterator roles.
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players.LocalPlayer",
            "local localPlayer = Players.LocalPlayer",
        ),
        (
            "local Players = game:GetService(\"Players\")\nlocal a = Players.localPlayer",
            "local localPlayer = Players.localPlayer",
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
            "local playerDataStore = DataStoreService:GetDataStore",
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
        // Rule 7: stdlib aliases (per-family naming policy), before compound properties.
        ("local a = math.floor", "local floor = math.floor"),
        ("local a = table.insert", "local tableInsert = table.insert"),
        ("local a = string.format", "local stringFormat = string.format"),
        ("local a = task.wait", "local taskWait = task.wait"),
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
fn bare_global_aliases_are_named() {
    for (code, expected) in [
        ("local a = pcall", "local pcall = pcall"),
        ("local m = math", "local math = math"),
        ("local a = rawlen", "local rawlen = rawlen"),
        ("local a = warn", "local warn = warn"),
        ("local a = wait", "local wait = wait"),
        ("local a = task", "local task = task"),
        (
            "local a = coroutine.close",
            "local coroutineClose = coroutine.close",
        ),
        (
            "local a = debug.getmemorycategory",
            "local getmemorycategory = debug.getmemorycategory",
        ),
        ("local a = game", "local game = game"),
        ("local w = workspace", "local workspace = workspace"),
        ("local s = script", "local script = script"),
        (
            "local a = game.workspace",
            "local Workspace = game.workspace",
        ),
        ("local a = Workspace", "local Workspace = Workspace"),
        ("local a = Players", "local Players = Players"),
        (
            "local a = UserSettings",
            "local userSettings = UserSettings",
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
fn bare_global_aliases_reject_unknown_constructors_and_keywords() {
    for code in [
        "local a = Vector3",
        "local a = Instance",
        "local a = typeof",
        "local a = FakeService",
        "local a = io",
        "local a = bit",
        "local Package = script.Parent",
        "local a = math.huge",
        "local a = game:GetService(\"FakeService\")",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
    }
}

#[test]
fn bare_services_are_luau_only() {
    for dialect in [
        Dialect::Lua51,
        Dialect::Lua52,
        Dialect::Lua53,
        Dialect::Lua54,
        Dialect::LuaJit,
        Dialect::Default,
    ] {
        for code in [
            "local a = game",
            "local a = workspace",
            "local a = script",
            "local a = Players",
            "local a = ReplicatedStorage",
        ] {
            let (block, model) = Parser::default()
                .dialect(dialect)
                .parse_analyzed(code)
                .unwrap_or_else(|error| {
                    panic!("failed to analyze `{code}` as {dialect:?}: {error}")
                });
            let suggestions = suggest_names(&block, &model).unwrap_or_else(|error| {
                panic!("failed to suggest `{code}` as {dialect:?}: {error}")
            });
            assert!(
                suggestions.is_empty(),
                "`{code}` must stay ambient as {dialect:?}: {suggestions:?}"
            );
        }
    }
}

#[test]
fn bare_global_aliases_fail_closed_when_unstable() {
    for code in [
        "local pcall = {}\nlocal a = pcall",
        "pcall = {}\nlocal a = pcall",
        "local math = {}\nlocal a = math",
        "math = {}\nlocal a = math",
        "load(\"return 1\")\nlocal a = math",
        "setfenv(1, {})\nlocal a = math",
        "local game = {}\nlocal a = game",
        "game = {}\nlocal a = game",
        "local Players = {}\nlocal a = Players",
        "Players = {}\nlocal a = Players",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
    }
}

#[test]
fn bare_global_alias_chains_apply_through_variables() {
    let code = "local source = pcall\nlocal copy = source\nreturn copy";
    let (mut block, model) = analyze(code);
    let source = local_symbol(&model, "source");
    let copy = local_symbol(&model, "copy");
    assert_eq!(
        suggest_symbol_name(&block, &model, source).expect("source suggestion"),
        Some("pcall".to_owned())
    );
    assert_eq!(
        suggest_symbol_name(&block, &model, copy).expect("copy suggestion"),
        Some("pcall".to_owned())
    );
    rename_symbol(&mut block, &model, source, "pcall").expect("rename the alias source");
    let output = generate(&block);
    assert!(output.contains("local pcall = pcall"), "{output}");
    assert!(output.contains("local copy = pcall"), "{output}");

    let (mut block, model) = analyze("local value = rawlen\nreturn value");
    let value = local_symbol(&model, "value");
    let suggested = suggest_symbol_name(&block, &model, value)
        .expect("suggest rawlen")
        .expect("rawlen is covered");
    assert_eq!(suggested, "rawlen");
    let mut options = RenameOptions::default();
    options.reserved_names.push("rawlen".to_owned());
    assert_eq!(
        rename_symbol_with_options(&mut block, &model, value, &suggested, &options),
        Err(RenameSymbolError::Conflict {
            name: "rawlen".to_owned()
        })
    );
    rename_symbol(&mut block, &model, value, &suggested).expect("variables rename");
    let output = generate(&block);
    assert!(output.contains("local rawlen = rawlen"), "{output}");
}

#[test]
fn game_workspace_aliases_apply_through_variables() {
    let (mut block, model) = analyze("local service = game.workspace\nreturn service");
    let service = local_symbol(&model, "service");
    assert_eq!(
        suggest_symbol_name(&block, &model, service).expect("workspace suggestion"),
        Some("Workspace".to_owned())
    );
    rename_symbol(&mut block, &model, service, "Workspace").expect("rename the workspace alias");
    let output = generate(&block);
    assert!(
        output.contains("local Workspace = game.workspace"),
        "{output}"
    );
}

#[test]
fn single_symbol_receiver_exemption_requires_the_finalized_exact_name() {
    let (block, model) = analyze(
        "local a = workspace:FindFirstChildOfClass(\"BillboardGui\")\nlocal b = a.Adornee\nreturn a, b",
    );
    let b = local_symbol(&model, "b");
    assert_eq!(
        suggest_symbol_name(&block, &model, b).expect("single-symbol suggestion"),
        None,
        "an unrenamed non-exact receiver must not be exempted"
    );

    let (block, model) = analyze(
        "local IXPService = game:GetService(\"IXPService\")\nlocal c = IXPService.Adornee\nreturn IXPService, c",
    );
    let c = local_symbol(&model, "c");
    assert_eq!(
        suggest_symbol_name(&block, &model, c).expect("single-symbol suggestion"),
        Some("ixpServiceAdornee".to_owned())
    );

    let (block, model) = analyze(
        "local source = workspace:FindFirstChild(\"Boss\")\nlocal d = source.Health\nreturn source, d",
    );
    let d = local_symbol(&model, "d");
    assert_eq!(
        suggest_symbol_name(&block, &model, d).expect("single-symbol suggestion"),
        Some("sourceHealth".to_owned())
    );
}

#[test]
fn callbacks_handle_function_statements_keyframes_and_methods() {
    for (code, expected) in [
        (
            "local remote: RemoteFunction = nil\nfunction remote.OnServerInvoke(a, item) return a, item end",
            "function remote.OnServerInvoke(player, item)",
        ),
        (
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nfunction MarketplaceService.ProcessReceipt(a) return a end",
            "function MarketplaceService.ProcessReceipt(receiptInfo)",
        ),
        (
            "local track: AnimationTrack = nil\ntrack.KeyframeReached:Connect(function(a) print(a) end)",
            "function(keyframeName)",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    for (code, kept) in [
        (
            "local remote: RemoteFunction = nil\nfunction remote:OnServerInvoke(a) return a end",
            "function remote:OnServerInvoke(a)",
        ),
        (
            "local marker: KeyframeMarker = nil\nmarker.KeyframeReached:Connect(function(a) print(a) end)",
            "function(a)",
        ),
        (
            "local Players = game:GetService(\"Players\")\nPlayers.PlayerAdded = function(a) print(a) end",
            "function(a)",
        ),
        (
            "local Players = game:GetService(\"Players\")\nfunction Players.PlayerAdded(a) print(a) end",
            "function Players.PlayerAdded(a)",
        ),
        (
            "local remote: RemoteFunction = nil\nremote.OnServerInvoke:Connect(function(a) print(a) end)",
            "function(a)",
        ),
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
        assert!(output.contains(kept), "{output}");
    }
}

#[test]
fn subclasses_and_world_roots_use_the_expanded_getters() {
    for (code, expected) in [
        (
            "local seat: Seat = nil\nlocal a = seat:GetMass()",
            "local mass = seat:GetMass()",
        ),
        (
            "local terrain: Terrain = nil\nlocal a = terrain:GetTouchingParts()",
            "local touchingParts = terrain:GetTouchingParts()",
        ),
        (
            "local mesh: TriangleMeshPart = nil\nlocal a = mesh:GetMass()",
            "local mass = mesh:GetMass()",
        ),
        (
            "local form: FormFactorPart = nil\nlocal a = form:GetConnectedParts()",
            "local connectedParts = form:GetConnectedParts()",
        ),
        (
            "local world: WorldModel = nil\nlocal a = world:Raycast(origin, direction, params)",
            "local raycastResult = world:Raycast",
        ),
        (
            "local world: WorldModel = nil\nlocal a = world:GetPartBoundsInBox(cf, size, params)",
            "local partsInBox = world:GetPartBoundsInBox",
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
        "local character: Character = nil\nlocal a = character:GetExtentsSize()",
        "local part: Part = nil\nlocal a = part:Raycast(origin, direction, params)",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
    }
}

#[test]
fn clone_and_tween_create_results_are_tracked_but_not_renamed() {
    let code = r#"
        local template: Humanoid = nil
        local clone = template:Clone()
        local a = clone.Health
        return template, clone, a
    "#;
    let (output, count) = rename(code);
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local clone = template:Clone()"),
        "{output}"
    );
    assert!(
        output.contains("local cloneHealth = clone.Health"),
        "{output}"
    );

    let code = r#"
        local TweenService = game:GetService("TweenService")
        local fadeOut = TweenService:Create(ui, info, goal)
        fadeOut.Completed:Connect(function(a) print(a) end)
        return fadeOut
    "#;
    let (output, count) = rename(code);
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local fadeOut = TweenService:Create"),
        "{output}"
    );
    assert!(output.contains("function(playbackState)"), "{output}");
}

#[test]
fn plain_group_and_product_results_are_not_tracked_as_instances() {
    for (code, kept) in [
        (
            "local GroupService = game:GetService(\"GroupService\")\nlocal groupInfo = GroupService:GetGroupInfoAsync(group)\nlocal a = groupInfo.DisplayName\nreturn GroupService, groupInfo, a",
            "local a = groupInfo.DisplayName",
        ),
        (
            "local MarketplaceService = game:GetService(\"MarketplaceService\")\nlocal productInfo = MarketplaceService:GetProductInfo(id)\nlocal a = productInfo.DisplayName\nreturn MarketplaceService, productInfo, a",
            "local a = productInfo.DisplayName",
        ),
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
        assert!(output.contains(kept), "{output}");
    }
}

#[test]
fn workspace_terrain_and_model_primary_part_track_their_result_shapes() {
    let code = r#"
        local terrain = workspace.Terrain
        local a = terrain:GetMass()
        return terrain, a
    "#;
    let (output, count) = rename(code);
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local workspaceTerrain = workspace.Terrain"),
        "{output}"
    );
    assert!(
        output.contains("local mass = workspaceTerrain:GetMass()"),
        "{output}"
    );

    let code = r#"
        local model: Model = nil
        local primary = model.PrimaryPart
        local a = primary:GetMass()
        return model, primary, a
    "#;
    let (output, count) = rename(code);
    assert!(count > 0, "{output}");
    assert!(
        output.contains("local modelPrimaryPart = model.PrimaryPart"),
        "{output}"
    );
    assert!(
        output.contains("local mass = modelPrimaryPart:GetMass()"),
        "{output}"
    );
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
fn rule_eight_uses_unchanged_receiver_when_candidate_conflicts_in_variables() {
    let code = "local boss = 1\nlocal source = workspace:FindFirstChild(\"Boss\")\nlocal x = source.Health\nprint(boss, source, x)";

    let (mut block, model) = analyze(code);
    let source = local_symbol(&model, "source");
    let x = local_symbol(&model, "x");
    let suggestions = suggest_names(&block, &model).expect("suggestion must succeed");
    assert_eq!(suggestions.len(), 2);
    assert_eq!(suggestions[0].symbol, source);
    assert_eq!(suggestions[0].suggested_name, "boss");
    assert_eq!(suggestions[1].symbol, x);
    assert_eq!(suggestions[1].suggested_name, "bossHealth");

    // Heuristics does not resolve conflicts; variables::rename_symbol rejects `boss`.
    let conflict = rename_symbol(&mut block, &model, source, "boss")
        .expect_err("visible conflict must be rejected by variables::rename_symbol");
    assert_eq!(
        conflict,
        RenameSymbolError::Conflict {
            name: "boss".to_owned()
        }
    );

    // Since `source` stayed unchanged, single-symbol suggestion uses `source` directly.
    assert_eq!(
        suggest_symbol_name(&block, &model, x).expect("single suggestion"),
        Some("sourceHealth".to_owned())
    );
    rename_symbol(&mut block, &model, x, "sourceHealth").expect("non-conflicting rename");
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
}

#[test]
fn conflict_and_reserved_name_checks_stay_in_variables_not_heuristics() {
    let code =
        "local Players = 1\nlocal source = game:GetService(\"Players\")\nprint(Players, source)";
    let (mut block, model) = analyze(code);
    let source = local_symbol(&model, "source");
    assert_eq!(
        suggest_symbol_name(&block, &model, source).expect("candidate is suggested read-only"),
        Some("Players".to_owned())
    );
    assert_eq!(
        rename_symbol(&mut block, &model, source, "Players"),
        Err(RenameSymbolError::Conflict {
            name: "Players".to_owned()
        })
    );

    let (mut block, model) = analyze("local source = game:GetService(\"Players\")");
    let source = local_symbol(&model, "source");
    let suggested = suggest_symbol_name(&block, &model, source)
        .expect("candidate is suggested")
        .expect("service is covered");
    assert_eq!(suggested, "Players");

    let mut rename_options = RenameOptions::default();
    rename_options.reserved_names.push("Players".to_owned());
    assert_eq!(
        rename_symbol_with_options(&mut block, &model, source, &suggested, &rename_options),
        Err(RenameSymbolError::Conflict {
            name: "Players".to_owned()
        })
    );
    assert!(generate(&block).contains("local source = game:GetService"));
}

#[test]
fn naming_styles_and_module_styles_are_configurable() {
    let options = HeuristicOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicOptions::default()
    };
    let (output, count) =
        rename_with_options("local a = game:GetService(\"TweenService\")", &options);
    assert_eq!(count, 1);
    assert!(output.contains("local tween_service = game:GetService"));

    let options = HeuristicOptions {
        naming_style: NamingStyle::PascalCase,
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options(
        "local humanoid: Humanoid = nil\nlocal a = humanoid.Health",
        &options,
    );
    assert_eq!(count, 1);
    assert!(output.contains("local HumanoidHealth = humanoid.Health"));
}

#[test]
fn preserve_keeps_mixed_separator_open_names() {
    let options = HeuristicOptions {
        naming_style: NamingStyle::Preserve,
        ..HeuristicOptions::default()
    };
    for (code, expected) in [
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Inventory_v2\")",
            "local Inventory_v2 = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"myModule_helper\")",
            "local myModule_helper = model:FindFirstChild",
        ),
    ] {
        let (output, count) = rename_with_options(code, &options);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }
}

#[test]
fn require_and_loadstring_bindings_fail_closed() {
    let options = HeuristicOptions {
        module_style: NamingStyle::CamelCase,
        ..HeuristicOptions::default()
    };
    for code in [
        "local a = require(script.Parent.InventoryManager)",
        "local a = require(ReplicatedStorage.Shared.Config.LevelSystemConfig)",
        "local a = require(\"./utils/math_helpers\")",
        "local a = require(\"@self/Modules/Registry\")",
        "local a = require(\"./helpers/init\")",
        "local a = require(\"./Utils/Init.luau\")",
        "local a = require(\"../src/init\")",
        "local a = require(\"cjson.safe\")",
        "local a = require(\"gears.table\")",
        "local a = require(\"test.functional.ui.screen\")",
        "local a = require(\"nui.text\")",
        "local a = require(\"telescope.builtin\")",
        "local a = require(\"./config.store\")",
        "local a = require(\"socket.http\")",
        "local a = require(\"./player.server.luau\")",
        "local a = require(\"./hud.client.luau\")",
        "local a = require(\"./inventory.v2\")",
        "local a = loadstring(game:HttpGet(repo .. \"Library.lua\"))()",
        "local a = loadstring(game:HttpGet(repo .. \"addons/ThemeManager.lua\"))()",
    ] {
        let (output, count) = rename(code);
        assert_eq!(count, 0, "`{code}` must fail closed:\n{output}");
        let (output, count) = rename_with_options(code, &options);
        assert_eq!(
            count, 0,
            "`{code}` must fail closed regardless of module_style:\n{output}"
        );
    }

    let (output, count) = rename("local b = require\nlocal a = b(\"gw.core.config\")\nreturn a");
    assert_eq!(count, 1, "only bare `require` alias may rename:\n{output}");
    assert!(
        output.contains("local require = require"),
        "expected bare `require` alias rename:\n{output}"
    );
    assert!(
        output.contains("local a = require('gw.core.config')")
            || output.contains("local a = require(\"gw.core.config\")"),
        "aliased `require` call must stay unrenamed:\n{output}"
    );
}

#[test]
fn unknown_title_case_child_names_fail_closed_while_curated_words_stay_whole() {
    for (child, expected) in [
        ("Highlight", "highlight"),
        ("Cooldown", "cooldown"),
        ("FootstepSounds", "footstepSounds"),
        ("Footsteps", "footsteps"),
        ("DropdownButton", "dropdownButton"),
        ("CheckpointEvent", "checkpointEvent"),
        ("Autocomplete", "autocomplete"),
    ] {
        let code = format!("local a = script:WaitForChild(\"{child}\")\nreturn a");
        let (output, count) = rename(&code);
        assert_eq!(count, 1, "`{child}` must rename cleanly:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = script:WaitForChild")),
            "expected `{expected}` for `{child}`:\n{output}"
        );
    }

    for child in [
        "Moonlight",
        "Starlight",
        "Sunbeam",
        "Sidewalk",
        "Overtime",
        "Backfire",
    ] {
        let code = format!("local a = script:WaitForChild(\"{child}\")\nreturn a");
        let (output, count) = rename(&code);
        assert_eq!(
            count, 0,
            "unknown TitleCase `{child}` must fail closed rather than splitting:\n{output}"
        );
    }
}

#[test]
fn expanded_vocabulary_rig_tags_and_delimited_proper_names_rename_cleanly() {
    for (child, expected) in [
        ("Quit", "quit"),
        ("Bolt", "bolt"),
        ("Knife", "knife"),
        ("Swing", "swing"),
        ("SeatWeld", "seatWeld"),
        ("RootJoint", "rootJoint"),
        ("ChatSettings", "chatSettings"),
        ("ChatConstants", "chatConstants"),
        ("ReplicaController", "replicaController"),
        ("AcrylicFrame", "acrylicFrame"),
        ("PropertiesFrame", "propertiesFrame"),
        ("Utilities", "utilities"),
        ("R15Slash", "r15Slash"),
        ("R15Lunge", "r15Lunge"),
        ("SitR15", "sitR15"),
        ("R6Camera", "r6Camera"),
        ("Map3D", "map3D"),
        ("Camera2D", "camera2D"),
        ("Gui3D", "gui3D"),
        ("Jeff_Laugh", "jeffLaugh"),
        ("RakeTheme", "rakeTheme"),
        ("Haoshoku Sound", "haoshokuSound"),
    ] {
        let code = format!("local a = script:WaitForChild(\"{child}\")\nreturn a");
        let (output, count) = rename(&code);
        assert_eq!(count, 1, "`{child}` must rename:\n{output}");
        assert!(
            output.contains(&format!("local {expected} = script:WaitForChild")),
            "expected `{expected}` for `{child}`:\n{output}"
        );
    }

    for child in [
        "Mag",
        "Util",
        "Anim",
        "Cfg",
        "Pos",
        "Cam",
        "CurveUtil",
        "MagOut",
        "g33",
        "a12",
        "Jeff",
        "Rake",
    ] {
        let code = format!("local a = script:WaitForChild(\"{child}\")\nreturn a");
        let (output, count) = rename(&code);
        assert_eq!(count, 0, "`{child}` must fall through unrenamed:\n{output}");
    }
}

#[test]
fn legacy_lowercase_local_player_tracks_downstream_character_and_humanoid() {
    let code = r#"
        local Players = game:GetService("Players")
        local a = Players.localPlayer
        local b = a.Character
        if b then
            local c = b:FindFirstChildOfClass("Humanoid")
            return c
        end
    "#;
    let (output, count) = rename(code);
    assert_eq!(
        count, 3,
        "expected localPlayer/character/humanoid:\n{output}"
    );
    assert!(
        output.contains("local localPlayer = Players.localPlayer"),
        "{output}"
    );
    assert!(
        output.contains("local character = localPlayer.Character"),
        "{output}"
    );
    assert!(
        output.contains("local humanoid = character:FindFirstChildOfClass('Humanoid')")
            || output.contains("local humanoid = character:FindFirstChildOfClass(\"Humanoid\")"),
        "{output}"
    );
}

#[test]
fn preserve_keeps_underscored_exact_property_spelling() {
    let options = HeuristicOptions {
        naming_style: NamingStyle::Preserve,
        ..HeuristicOptions::default()
    };
    let code = "local lighting: Lighting = nil\nlocal a = lighting.ColorShift_Bottom";
    let (output, count) = rename_with_options(code, &options);
    assert_eq!(count, 1);
    assert!(
        output.contains("local lighting_ColorShift_Bottom = lighting.ColorShift_Bottom"),
        "exact underscored properties must stay unsplit under preserve:\n{output}"
    );

    let (output, count) = rename(code);
    assert_eq!(count, 1);
    assert!(
        output.contains("local lightingColorShiftBottom = lighting.ColorShift_Bottom"),
        "the conventional compound style still normalizes the property:\n{output}"
    );
}

#[test]
fn custom_rules_take_precedence_and_still_format_safely() {
    let options = HeuristicOptions {
        custom_rules: vec![
            CustomHeuristicRule::new("Compute", "custom value").with_receiver("math"),
            CustomHeuristicRule::new("Request", "network result"),
        ],
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options(
        "local a = math.Compute\nlocal b = service:Request()\nprint(a, b)",
        &options,
    );
    assert_eq!(count, 2);
    assert!(
        output.contains("local customValue = math.Compute"),
        "{output}"
    );
    assert!(
        output.contains("local networkResult = service:Request()"),
        "{output}"
    );

    let options = HeuristicOptions {
        custom_rules: vec![CustomHeuristicRule::new("Compute", "_bad")],
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options("local a = service:Compute()", &options);
    assert_eq!(count, 0);
    assert!(output.contains("local a = service:Compute()"));
}

#[test]
fn whole_file_suggestions_track_chained_candidates_and_skip_no_ops() {
    let code = r#"
        local v1 = game:GetService("Players")
        local v2 = v1.LocalPlayer
        local v3 = v2.Character
        local v4 = v3.Humanoid
        local v5 = v4.Health
        return v1, v2, v3, v4, v5
    "#;
    let (block, model) = analyze(code);
    let suggestions = suggest_names(&block, &model).expect("whole file must suggest");
    assert_eq!(suggestions.len(), 5, "{suggestions:?}");
    assert!(suggestions
        .iter()
        .any(|item| item.current_name == "v1" && item.suggested_name == "Players"));
    assert!(suggestions
        .iter()
        .any(|item| item.current_name == "v5" && item.suggested_name == "humanoidHealth"));

    let (output, count) = rename(code);
    assert_eq!(count, 5, "{output}");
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
fn single_symbol_entry_points_suggest_only_the_target() {
    let code = "local a = math.floor\nlocal b = string.format\nprint(a, b)";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    let b = local_symbol(&model, "b");

    assert_eq!(
        suggest_symbol_name(&block, &model, a).expect("suggest a"),
        Some("floor".to_owned())
    );
    assert_eq!(
        suggest_symbol_name(&block, &model, b).expect("suggest b"),
        Some("stringFormat".to_owned())
    );

    let suggested = suggest_symbol_name(&block, &model, a)
        .expect("single suggestion")
        .expect("a is covered");
    assert_eq!(suggested, "floor");
    rename_symbol(&mut block, &model, a, &suggested).expect("variables rename");
    let output = generate(&block);
    assert!(output.contains("local floor = math.floor"), "{output}");
    assert!(output.contains("local b = string.format"), "{output}");
    assert!(output.contains("print(floor, b)"), "{output}");

    let (block, model) = analyze("local x = 1");
    let x = local_symbol(&model, "x");
    assert_eq!(
        suggest_symbol_name(&block, &model, x).expect("uncovered suggestion"),
        None
    );
    assert_eq!(
        suggest_symbol_name(&block, &model, SymbolId(9_999)).expect_err("unknown"),
        HeuristicError::UnknownSymbol
    );
}

#[test]
fn competing_suggestions_let_variables_enforce_soundness() {
    let capture = "local floor = math.abs\nlocal value = math.floor\nprint(floor, value)";
    let (mut block, model) = analyze(capture);
    let value = local_symbol(&model, "value");
    let suggested = suggest_symbol_name(&block, &model, value)
        .expect("suggestion succeeds")
        .expect("value has a suggestion");
    assert_eq!(suggested, "floor");
    assert_eq!(
        rename_symbol(&mut block, &model, value, &suggested),
        Err(RenameSymbolError::Conflict {
            name: "floor".to_owned()
        })
    );

    let competing = "local first = math.floor\nlocal value = math.floor\nprint(first, value)";
    let (mut block, model) = analyze(competing);
    let value = local_symbol(&model, "value");
    let suggested = suggest_symbol_name(&block, &model, value)
        .expect("competing suggestion")
        .expect("value is covered");
    assert_eq!(suggested, "floor");
    rename_symbol(&mut block, &model, value, &suggested).expect("single target succeeds");
    let output = generate(&block);
    assert!(output.contains("local first = math.floor"), "{output}");
    assert!(output.contains("local floor = math.floor"), "{output}");
    assert!(!output.contains("floor_2"), "{output}");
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
fn unbound_identifiers_fail_fast_on_noop_uncovered_and_single_paths() {
    let (_, model) = analyze("local x = 1");
    let x = local_symbol(&model, "x");

    let unbound = parse_unanalyzed("local x = 1");
    let error = suggest_names(&unbound, &model).expect_err("uncovered whole-file call");
    assert_eq!(
        error,
        HeuristicError::UnresolvedIdentifier {
            name: "x".to_owned()
        }
    );
    assert_eq!(error.code(), "heuristic-naming/unresolved-identifier");

    let unbound = parse_unanalyzed("local x = 1");
    let error = suggest_symbol_name(&unbound, &model, x).expect_err("uncovered single call");
    assert_eq!(
        error,
        HeuristicError::UnresolvedIdentifier {
            name: "x".to_owned()
        }
    );

    let (_, model) = analyze("local Players = game:GetService(\"Players\")");
    let unbound = parse_unanalyzed("local Players = game:GetService(\"Players\")");
    let error = suggest_names(&unbound, &model).expect_err("no-op whole-file call");
    assert_eq!(
        error,
        HeuristicError::UnresolvedIdentifier {
            name: "Players".to_owned()
        }
    );
}

#[test]
fn symbol_targeted_options_and_errors_are_stable() {
    let code = "local a = game:GetService(\"Players\")";
    let (mut block, model) = analyze(code);
    let a = local_symbol(&model, "a");
    let options = HeuristicOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicOptions::default()
    };
    let suggested = suggest_symbol_name_with_options(&block, &model, a, &options)
        .expect("suggestion with options")
        .expect("service is covered");
    assert_eq!(suggested, "players");
    rename_symbol(&mut block, &model, a, &suggested).expect("apply suggested name");
    assert!(generate(&block).contains("local players = game:GetService"));

    let error = suggest_symbol_name(&block, &model, SymbolId(9_999)).expect_err("unknown symbol");
    assert_eq!(error.code(), "heuristic-naming/unknown-symbol");
    assert_eq!(error.to_string(), "the symbol is not in the model");
}

#[test]
fn contextual_binding_keywords_are_rejected_not_suffixed() {
    for keyword in ["read", "write"] {
        let code = format!(
            "local model: Model = nil\nlocal x = model:FindFirstChild(\"{keyword}\")\nreturn x"
        );
        let (block, model) = analyze(&code);

        let suggestions = suggest_names(&block, &model)
            .unwrap_or_else(|error| panic!("`{keyword}` must fail closed cleanly: {error}"));
        assert!(
            suggestions.is_empty(),
            "`{keyword}` must not be suggested as a binding target: {suggestions:?}"
        );
    }

    for keyword in ["read", "write", "typeof"] {
        let (block, model) = analyze("local x = helper:Fetch()\nreturn x");
        let options = HeuristicOptions {
            naming_style: NamingStyle::Preserve,
            custom_rules: vec![CustomHeuristicRule::new("Fetch", keyword)],
            ..HeuristicOptions::default()
        };
        let suggestions = suggest_names_with_options(&block, &model, &options)
            .unwrap_or_else(|error| panic!("`{keyword}` must fail closed cleanly: {error}"));
        assert!(
            suggestions.is_empty(),
            "`{keyword}` must not be suggested as a binding target: {suggestions:?}"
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

    let error =
        suggest_names(&block, &model).expect_err("the unbound function-name base must be rejected");
    assert_eq!(
        error,
        HeuristicError::UnresolvedIdentifier {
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
    let (output, count) = rename(code);
    assert_eq!(count, 2, "{output}");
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
    let (output, count) = rename(code);
    assert_eq!(count, 1, "only the receiver may be renamed:\n{output}");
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

    let options = HeuristicOptions {
        naming_style: NamingStyle::Preserve,
        ..HeuristicOptions::default()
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

        let (output, count) = rename_with_options(&code, &options);
        assert!(count > 0, "`{code}` preserve produced no rename:\n{output}");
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
fn exact_receivers_exempt_only_receiver_and_use_roblox_api_properties() {
    for (code, expected) in [
        (
            "local a = workspace:FindFirstChildOfClass(\"BillboardGui\")\nlocal b = a.Adornee\nreturn a, b",
            "local billboardGuiAdornee = billboardGui.Adornee",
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

    for (code, kept) in [
        (
            "local model = workspace:FindFirstChildOfClass(\"Model\")\nlocal a = model.faiwtlwexu\nreturn model, a",
            "local a = model.faiwtlwexu",
        ),
        (
            "local ixp = game:GetService(\"IXPService\")\nlocal a = ixp.XtpConfig\nreturn ixp, a",
            "local a = IXPService.XtpConfig",
        ),
        (
            "local model: Model = nil\nlocal a = model.Variaveis\nreturn model, a",
            "local a = model.Variaveis",
        ),
        (
            "local model: Model = nil\nlocal a = model.Yelp\nreturn model, a",
            "local a = model.Yelp",
        ),
        (
            "local model: Model = nil\nlocal a = model.Util\nreturn model, a",
            "local a = model.Util",
        ),
        (
            "local model: Model = nil\nlocal a = model.Args\nreturn model, a",
            "local a = model.Args",
        ),
        (
            "local model: Model = nil\nlocal a = model.WsBVisible\nreturn model, a",
            "local a = model.WsBVisible",
        ),
        (
            "local QPlayer: Part = nil\nlocal a = QPlayer.Position\nreturn QPlayer, a",
            "local a = QPlayer.Position",
        ),
    ] {
        let (output, _) = rename(code);
        assert!(
            output.contains(kept),
            "rejected property `{code}` must not rename:\n{output}"
        );
    }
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
        let (block, model) = Parser::default()
            .dialect(dialect)
            .parse_analyzed(&code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze as {dialect:?}: {error}"));
        let suggestions = suggest_names(&block, &model)
            .unwrap_or_else(|error| panic!("`{code}` must suggest as {dialect:?}: {error}"));
        let suggested = suggestions
            .iter()
            .find(|item| item.current_name == "a")
            .map(|item| item.suggested_name.as_str());
        assert_eq!(suggested, expected, "`{code}` as {dialect:?}");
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
        ("string.sub", "stringSub"),
        ("string.find", "stringFind"),
        ("string.gsub", "stringGsub"),
        ("string.lower", "stringLower"),
        ("string.char", "stringChar"),
        ("table.concat", "tableConcat"),
        ("table.remove", "tableRemove"),
        ("table.sort", "tableSort"),
        ("bit32.bor", "bor"),
        ("os.clock", "osClock"),
        ("os.time", "osTime"),
        ("os.date", "osDate"),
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
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Neck\")",
            "local neck = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Right Shoulder\")",
            "local rightShoulder = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Left Hip\")",
            "local leftHip = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Terrain\")",
            "local terrain = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Shirt\")",
            "local shirt = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Configuration\")",
            "local configuration = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Grip\")",
            "local grip = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"leaderstats\")",
            "local leaderstats = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Thumbnail\")",
            "local thumbnail = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Framework\")",
            "local framework = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"Library\")",
            "local library = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"rightshoulder\")",
            "local rightShoulder = model:FindFirstChild",
        ),
        (
            "local model: Model = nil\nlocal a = model:FindFirstChild(\"workspaceterrain\")",
            "local workspaceTerrain = model:FindFirstChild",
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

    let options = HeuristicOptions {
        naming_style: NamingStyle::PascalCase,
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options(
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")",
        &options,
    );
    assert_eq!(count, 1);
    assert!(output.contains("local MaxHealth = model:FindFirstChild"));

    let options = HeuristicOptions {
        naming_style: NamingStyle::SnakeCase,
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options(
        "local model: Model = nil\nlocal a = model:FindFirstChild(\"maxhealth\")",
        &options,
    );
    assert_eq!(count, 1);
    assert!(output.contains("local max_health = model:FindFirstChild"));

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
        "eatpow",
        "goplay",
        "bor",
        "uid",
        "CFrame",
        "ffi",
        "LuaJIT",
        "luajit",
        "A-Chassis Tune",
        "foo",
        "obby",
        "countlz",
        "dofile",
        "gmatch",
        "gsub",
        "pcall",
        "lshift",
        "rshift",
        "stderr",
        "stdin",
        "stdout",
        "tostring",
        "unpack",
        "uibag",
        "xbag",
        "ysky",
        "uihat",
        "onbag",
        "yknee",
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
        (
            "local a = table.insert",
            "local tableInsert = table.insert",
        ),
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
    for length in 3..=16 {
        for _ in 0..100 {
            let candidate = random_from(&mut state, b"abcdefghijklmnopqrstuvwxyz", length);
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{candidate}\")\nreturn model, a"
            );
            let (block, model) = analyze(&code);
            let suggestions = suggest_names(&block, &model).expect("fuzz suggestion succeeds");
            for suggestion in suggestions {
                assert!(
                    !suggestion
                        .suggested_name
                        .bytes()
                        .any(|byte| byte == b'_' || byte.is_ascii_uppercase()),
                    "random string `{candidate}` leaked multi-token suggestion `{}`",
                    suggestion.suggested_name
                );
            }

            let consonants = random_letters(&mut state, length);
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{consonants}\")\nreturn model, a"
            );
            let (block, model) = analyze(&code);
            let suggestions =
                suggest_names(&block, &model).expect("consonant fuzz suggestion succeeds");
            assert!(
                suggestions.len() <= 1,
                "random consonants `{consonants}` produced multiple suggestions: {suggestions:?}"
            );
            for suggestion in &suggestions {
                assert_eq!(
                    suggestion.suggested_name, consonants,
                    "random consonants `{consonants}` leaked a word-split suggestion"
                );
                assert!(
                    !suggestion
                        .suggested_name
                        .bytes()
                        .any(|byte| byte == b'_' || byte.is_ascii_uppercase()),
                    "random consonants `{consonants}` leaked markers in `{}`",
                    suggestion.suggested_name
                );
            }
            if length >= 6 {
                assert!(
                    suggestions.is_empty(),
                    "random consonants `{consonants}` of length {length} must not rename: \
                     {suggestions:?}"
                );
            }

            let candidate = format!("9{}", random_letters(&mut state, length));
            let code = format!(
                "local model: Model = nil\nlocal a = model:FindFirstChild(\"{candidate}\")\nreturn model, a"
            );
            let (_, count) = rename(&code);
            assert_eq!(count, 0, "leading-digit open string `{candidate}` renamed");
        }
    }
}

#[test]
fn names_that_already_match_are_no_ops() {
    let (block, model) = analyze("local Players = game:GetService(\"Players\")");
    let suggestions = suggest_names(&block, &model).expect("no-op must succeed");
    assert!(suggestions.is_empty());
}

#[test]
fn bracket_indexing_works_across_services_stdlib_getters_properties_and_callbacks() {
    for (code, expected) in [
        (
            "local a = game['Run Service']",
            "local RunService = game['Run Service']",
        ),
        ("local a = math['floor']", "local floor = math['floor']"),
        (
            "local a = table['insert']",
            "local tableInsert = table['insert']",
        ),
        ("local a = os['time']", "local osTime = os['time']"),
        (
            "local a = game['Players']['LocalPlayer']",
            "local localPlayer = game['Players']['LocalPlayer']",
        ),
        (
            "local humanoid: Humanoid = nil\nlocal a = humanoid['WalkSpeed']",
            "local humanoidWalkSpeed = humanoid['WalkSpeed']",
        ),
        ("local a = script['Tools']", "local tools = script['Tools']"),
        (
            "game['Run Service']['Stepped']:connect(function(a, b) print(a, b) end)",
            "function(time, deltaTime)",
        ),
    ] {
        let (output, count) = rename(code);
        assert!(count > 0, "`{code}` produced no rename:\n{output}");
        assert!(
            output.contains(expected),
            "`{code}` did not contain `{expected}`:\n{output}"
        );
    }

    let rule = CustomHeuristicRule::new("Compute", "customValue").with_receiver("math");
    let options = HeuristicOptions {
        custom_rules: vec![rule],
        ..HeuristicOptions::default()
    };
    let (output, count) = rename_with_options("local a = math['Compute']\nreturn a", &options);
    assert_eq!(count, 1, "{output}");
    assert!(
        output.contains("local customValue = math['Compute']"),
        "{output}"
    );
}

#[test]
fn cached_roblox_api_methods_fail_closed_consistently() {
    let code = r#"
        local a, b, c = script.FindFirstChild, script.FindFirstChildOfClass, script.WaitForChild
        local d, e = script.Clone, script.Destroy
        local f = script.GetChildren
        local g = script.IsA
        local h = workspace.FindPartsInRegion3
        return a, b, c, d, e, f, g, h
    "#;
    let (output, count) = rename(code);
    assert_eq!(
        count, 0,
        "cached Roblox methods must consistently fail closed:\n{output}"
    );
}

#[test]
fn actor_container_and_receiver_aware_lookups_avoid_collisions() {
    let code = r#"
        local ReplicatedStorage = game:GetService("ReplicatedStorage")
        local Players = game:GetService("Players")
        local localPlayer = Players.LocalPlayer
        local a = ReplicatedStorage:WaitForChild("Values")
        local b = localPlayer:WaitForChild("Values")
        local mainTarget: Instance = nil
        local otherTarget: Instance = nil
        local c = mainTarget:FindFirstChildWhichIsA("Frame")
        local d = otherTarget:FindFirstChildWhichIsA("Frame")
        return a, b, c, d
    "#;
    let (output, count) = rename(code);
    assert_eq!(count, 4, "{output}");
    assert!(
        output.contains("local values = ReplicatedStorage:WaitForChild('Values')")
            || output.contains("local values = ReplicatedStorage:WaitForChild(\"Values\")"),
        "{output}"
    );
    assert!(
        output.contains("local playerValues = localPlayer:WaitForChild('Values')")
            || output.contains("local playerValues = localPlayer:WaitForChild(\"Values\")"),
        "{output}"
    );
    assert!(
        output.contains("local mainTargetFrame = mainTarget:FindFirstChildWhichIsA"),
        "{output}"
    );
    assert!(
        output.contains("local otherTargetFrame = otherTarget:FindFirstChildWhichIsA"),
        "{output}"
    );
}

#[test]
fn unresolved_argument_and_receiver_lookups_fail_closed_while_clean_chains_rename() {
    let unresolved = r#"
        local Players = game:GetService("Players")
        local DataStoreService = game:GetService("DataStoreService")
        local sp = {}
        local a = Players:GetPlayerFromCharacter(sp.Parent)
        local l = {}
        local b = workspace:Raycast(l.Position, dir, params)
        local x: Instance = nil
        local c = x:FindFirstChildWhichIsA("Frame")
        local d = DataStoreService:GetDataStore("_package/eryn.io/Cmdr")
        return a, b, c, d
    "#;
    let (output, count) = rename(unresolved);
    assert_eq!(
        count, 0,
        "unresolved qualifiers must fail closed for the LLM:\n{output}"
    );

    let stripped_touched = r#"
        local Players = game:GetService("Players")
        local part: BasePart = nil
        part.Touched:Connect(function(v1)
            local v2 = v1.Parent:FindFirstChildWhichIsA("Humanoid")
            local v3 = Players:GetPlayerFromCharacter(v1.Parent)
            return v2, v3
        end)
    "#;
    let (output, count) = rename(stripped_touched);
    assert_eq!(count, 3, "{output}");
    assert!(output.contains("function(hit)"), "{output}");
    assert!(
        output.contains("local hitHumanoid = hit.Parent:FindFirstChildWhichIsA"),
        "{output}"
    );
    assert!(
        output.contains("local hitPlayer = Players:GetPlayerFromCharacter(hit.Parent)"),
        "{output}"
    );
}

#[test]
fn read_only_global_aliases_rename_even_when_global_is_used_below() {
    let code = r#"
        local b = script
        repeat
            wait(0)
        until script and script.Parent
        local c = workspace
        local d = next
        return b, c, d, workspace, next
    "#;
    let (output, count) = rename(code);
    assert_eq!(count, 3, "{output}");
    assert!(output.contains("local script = script"), "{output}");
    assert!(output.contains("local workspace = workspace"), "{output}");
    assert!(output.contains("local next = next"), "{output}");
}

#[test]
fn single_write_globals_and_uncataloged_child_reads_track_provenance() {
    let code = r#"
        sp = script.Parent
        sp.Handle.Touched:connect(function(a)
            local b = sp.Parent:FindFirstChild("Humanoid")
            local c = a.Parent:FindFirstChild("Right Arm")
            local d = a.Parent:FindFirstChildWhichIsA("Humanoid")
            local e = game.Players:GetPlayerFromCharacter(a.Parent)
            local f = game.Players:GetPlayerFromCharacter(sp.Parent)
            local g = sp.Handle
            return b, c, d, e, f, g
        end)
    "#;
    let (output, count) = rename(code);
    assert_eq!(count, 5, "{output}");
    assert!(output.contains("function(hit)"), "{output}");
    assert!(
        output.contains("local humanoid = sp.Parent:FindFirstChild"),
        "{output}"
    );
    assert!(
        output.contains("local rightArm = hit.Parent:FindFirstChild"),
        "{output}"
    );
    assert!(
        output.contains("local hitHumanoid = hit.Parent:FindFirstChildWhichIsA"),
        "{output}"
    );
    assert!(
        output.contains("local hitPlayer = game.Players:GetPlayerFromCharacter(hit.Parent)"),
        "{output}"
    );
    assert!(
        output.contains("local f = game.Players:GetPlayerFromCharacter(sp.Parent)"),
        "{output}"
    );
    assert!(output.contains("local g = sp.Handle"), "{output}");

    let chained = r#"
        local ReplicatedStorage = game:GetService("ReplicatedStorage")
        ReplicatedStorage.Remotes.DamageEvent.OnServerEvent:Connect(function(p, amount)
            return p, amount
        end)
        local Players = game:GetService("Players")
        local character = Players.LocalPlayer.Character
        local j = character.HumanoidRootPart:WaitForChild("RootJoint")
        return j
    "#;
    let (output, count) = rename(chained);
    assert_eq!(count, 2, "{output}");
    assert!(output.contains("return player, amount"), "{output}");
    assert!(
        output.contains("local rootJoint = character.HumanoidRootPart:WaitForChild"),
        "{output}"
    );

    let unsafe_globals = r#"
        sp = script.Parent
        sp = other
        sp.Handle.Touched:connect(function(a)
            return a
        end)
        local p = script._private
        p.Touched:Connect(function(b)
            return b
        end)
        local part: Part = nil
        local pos = part.Position
        local x = pos:FindFirstChild("Child")
        local sig = part.Touched
        local y = sig:FindFirstChild("Child")
        return x, y
    "#;
    let (output, count) = rename(unsafe_globals);
    assert_eq!(
        count, 1,
        "only `pos` (part.Position) should rename:\n{output}"
    );
    assert!(
        output.contains("local partPosition = part.Position"),
        "{output}"
    );
    assert!(output.contains("function(a)"), "{output}");
    assert!(output.contains("function(b)"), "{output}");
    assert!(
        output.contains("local x = partPosition:FindFirstChild"),
        "{output}"
    );
    assert!(output.contains("local y = sig:FindFirstChild"), "{output}");
}

#[test]
fn non_stdlib_bindings_cannot_claim_stdlib_global_table_names() {
    for child in [
        "Table",
        "Math",
        "String",
        "Debug",
        "Task",
        "Buffer",
        "Vector",
        "Coroutine",
    ] {
        let code = format!("local a = script:WaitForChild(\"{child}\")\nreturn a");
        let (output, count) = rename(&code);
        assert_eq!(
            count, 0,
            "non-stdlib child `{child}` must not claim stdlib global:\n{output}"
        );
    }

    let stdlib_aliases = r#"
        local a = table
        local b = math
        local c = string
        local d = task
        return a, b, c, d
    "#;
    let (output, count) = rename(stdlib_aliases);
    assert_eq!(count, 4, "{output}");
    assert!(output.contains("local table = table"), "{output}");
    assert!(output.contains("local math = math"), "{output}");
    assert!(output.contains("local string = string"), "{output}");
    assert!(output.contains("local task = task"), "{output}");
}

#[test]
fn multi_node_exports_same_name_child_guard_and_weak_root_preservation() {
    let exported_module = r#"
        local v0 = script
        local v1 = require(script.Parent.Theme)
        local function v2(x)
            return x
        end
        return {
            Runner = v0,
            ThemeManager = v1,
            HandleClick = v2,
        }
    "#;
    let (output, count) = rename(exported_module);
    assert_eq!(count, 3, "{output}");
    assert!(output.contains("local runner = script"), "{output}");
    assert!(output.contains("local themeManager = require"), "{output}");
    assert!(output.contains("local function handleClick(x)"), "{output}");

    let descriptive_root = r#"
        local AdvancedRespawnScript = script
        return AdvancedRespawnScript.Parent
    "#;
    let (output, count) = rename(descriptive_root);
    assert_eq!(
        count, 0,
        "descriptive root alias must not downgrade to `script`:\n{output}"
    );

    let same_name_child = r#"
        local frame: Frame = nil
        local a = frame:WaitForChild("Frame")
        local checkpoint: BasePart = nil
        local b = checkpoint:WaitForChild("Checkpoint")
        local c = script:WaitForChild("Frame")
        local d = c:WaitForChild("Frame")
        return a, b, c, d
    "#;
    let (output, count) = rename(same_name_child);
    assert_eq!(
        count, 1,
        "only `c` (script:WaitForChild('Frame')) should rename; same-name children must fail closed:\n{output}"
    );
    assert!(output.contains("local a = frame:WaitForChild"), "{output}");
    assert!(
        output.contains("local b = checkpoint:WaitForChild"),
        "{output}"
    );
    assert!(
        output.contains("local frame = script:WaitForChild"),
        "{output}"
    );
    assert!(output.contains("local d = frame:WaitForChild"), "{output}");
}

#[test]
fn top_down_hybrid_pipeline_context_extractor_and_dependency_classifier_work_end_to_end() {
    use r4::rules::rename::heuristics::{
        classify_unresolved_bindings, extract_symbol_context, rename_top_down_with_resolver,
        HybridRenameOptions, RenameSource, SymbolContextOptions,
    };

    let code = r#"
        local v0 = game:GetService("Players")
        local v1 = script.Parent.Parent
        local v2 = require(script.Parent.Theme)
        local v3 = v1.Configuration
        local v4 = v1:FindFirstChildWhichIsA("Frame")
        local v5 = v4:WaitForChild("Title")
        v2:CreateWindow({ Title = v5.Name })
        return v0, v2, v3, v4, v5
    "#;
    let (mut block, model) = analyze(code);

    let deps = classify_unresolved_bindings(&block, &model, &HeuristicOptions::default())
        .expect("dependency classification must succeed");
    let v1 = model.symbols.iter().find(|s| s.name == "v1").unwrap().id;
    let v2 = model.symbols.iter().find(|s| s.name == "v2").unwrap().id;
    let v3 = model.symbols.iter().find(|s| s.name == "v3").unwrap().id;
    let v4 = model.symbols.iter().find(|s| s.name == "v4").unwrap().id;
    assert_eq!(deps.independent, vec![v1, v2]);
    assert_eq!(deps.dependent.len(), 2);
    assert_eq!(deps.dependent[0].symbol, v3);
    assert_eq!(deps.dependent[0].depends_on, vec![v1]);
    assert_eq!(deps.dependent[1].symbol, v4);
    assert_eq!(deps.dependent[1].depends_on, vec![v1]);

    let v2_ctx = extract_symbol_context(&block, &model, v2, &SymbolContextOptions::default())
        .expect("context extraction must succeed");
    assert_eq!(v2_ctx.method_calls, vec!["CreateWindow".to_owned()]);
    assert!(v2_ctx.snippet.contains("CreateWindow"));

    let report = rename_top_down_with_resolver(
        &mut block,
        Dialect::Luau,
        &HybridRenameOptions::default(),
        |ctx| {
            if ctx.declaration.contains("script.Parent.Parent") {
                Some("notificationGui".to_owned())
            } else if ctx.method_calls.iter().any(|m| m == "CreateWindow") {
                Some("windowLibrary".to_owned())
            } else {
                None
            }
        },
    )
    .expect("top-down hybrid rename must succeed");

    assert_eq!(report.resolver_renames, 2, "{report:?}");
    assert_eq!(report.heuristic_renames, 4, "{report:?}");
    assert!(report.skipped_symbols.is_empty(), "{report:?}");
    assert_eq!(report.events[0].source, RenameSource::Heuristic);
    assert_eq!(report.events[0].new_name, "Players");

    let output = generate(&block);
    assert!(
        output.contains("local notificationGui = script.Parent.Parent"),
        "{output}"
    );
    assert!(output.contains("local windowLibrary = require"), "{output}");
    assert!(
        output.contains("local notificationGuiConfiguration = notificationGui.Configuration"),
        "{output}"
    );
    assert!(
        output.contains("local notificationGuiFrame = notificationGui:FindFirstChildWhichIsA"),
        "{output}"
    );
    assert!(
        output.contains("local title = notificationGuiFrame:WaitForChild"),
        "{output}"
    );
}

#[test]
fn top_down_pipeline_handles_iifes_typed_declarations_multi_return_and_root_aliases() {
    use r4::rules::rename::heuristics::{rename_top_down_with_resolver, HybridRenameOptions};

    let code = r#"
        local script = script
        local v0: Model = nil
        local v1, v2 = pcall(loadConfig)
        local v3 = (function()
            local v4 = game:GetService("Players")
            return v4
        end)()
        return script, v0, v1, v2, v3
    "#;
    let mut block = Parser::default()
        .luau()
        .parse(code)
        .expect("valid Luau script");

    let mut queried = Vec::new();
    let report = rename_top_down_with_resolver(
        &mut block,
        Dialect::Luau,
        &HybridRenameOptions::default(),
        |ctx| {
            queried.push((ctx.current_name.clone(), ctx.declaration.clone()));
            if ctx.declaration.contains(": Model") {
                Some("targetModel".to_owned())
            } else if ctx.current_name == "v2" && ctx.declaration.contains("pcall(loadConfig)") {
                Some("loadedConfig".to_owned())
            } else {
                None
            }
        },
    )
    .expect("top-down hybrid rename must succeed");

    assert!(
        queried.iter().all(|(name, _)| name != "script"),
        "already-named root alias must not be sent to resolver: {queried:?}"
    );
    assert_eq!(report.heuristic_renames, 1, "{report:?}");
    assert_eq!(report.resolver_renames, 2, "{report:?}");

    let output = generate(&block);
    assert!(
        output.contains("local targetModel: Model = nil"),
        "{output}"
    );
    assert!(
        output.contains("local v1, loadedConfig = pcall(loadConfig)"),
        "{output}"
    );
    assert!(
        output.contains("local Players = game:GetService"),
        "{output}"
    );
}
