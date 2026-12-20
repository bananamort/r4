//! Instance/shape tracking for heuristic name suggestion.
//!
//! Tracking only decides whether a matcher may suggest a name. It never mutates
//! or renames anything, and it fails closed whenever the model cannot prove an
//! immutable root.

use std::collections::HashMap;

use crate::nodes::{Arguments, Expression, FunctionCall, Prefix, Type};
use crate::semantic::{SemanticModel, SymbolId};

use super::exact::catalog::{
    canonical_service_name, is_roblox_api_event, is_roblox_api_method, is_roblox_api_property,
    is_roblox_class, is_roblox_service,
};
use super::support::{
    constant_string, first_string_argument, method_call_parts, prefix_member_access,
    single_string_argument,
};

/// What the heuristic pass knows about a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KnownInstance {
    /// A Roblox service selected from `game`.
    Service(String),
    /// A Roblox Instance of a known class.
    Instance(String),
}

impl KnownInstance {
    pub(crate) fn service(&self) -> Option<&str> {
        match self {
            Self::Service(name) => Some(name),
            Self::Instance(_) => None,
        }
    }

    pub(crate) fn class(&self) -> Option<&str> {
        match self {
            Self::Instance(name) | Self::Service(name) => Some(name),
        }
    }

    pub(crate) fn is_service(&self, service: &str) -> bool {
        self.service() == Some(service)
    }

    pub(crate) fn is_class(&self, class: &str) -> bool {
        self.class() == Some(class)
    }

    pub(crate) fn is_data_model(&self) -> bool {
        self.is_class("DataModel")
    }

    pub(crate) fn is_any_instance(&self) -> bool {
        matches!(self, Self::Instance(_) | Self::Service(_))
    }

    /// Returns whether this value owns a `CurrentCamera` property.
    pub(crate) fn is_camera_owner(&self) -> bool {
        self.is_class("Workspace") || self.is_class("ViewportFrame")
    }
}

/// Per-symbol instance tracker populated in source order.
pub(crate) struct Tracker<'a> {
    model: &'a SemanticModel,
    known: HashMap<SymbolId, KnownInstance>,
}

impl<'a> Tracker<'a> {
    pub(crate) fn new(model: &'a SemanticModel) -> Self {
        Self {
            model,
            known: HashMap::new(),
        }
    }

    /// Records a shape only while the symbol is provably immutable.
    pub(crate) fn track(&mut self, symbol: SymbolId, instance: KnownInstance) {
        if self.model.try_is_immutable(symbol) == Some(true) {
            self.known.insert(symbol, instance);
        }
    }

    /// Records read-only provenance for a chunk-level global assigned once
    /// (e.g. `sp = script.Parent`) while the global environment is closed.
    pub(crate) fn track_single_write_global(&mut self, symbol: SymbolId, instance: KnownInstance) {
        let Some(info) = self.model.try_symbol(symbol) else {
            return;
        };
        if info.kind == crate::semantic::SymbolKind::Global
            && info.write_count == 1
            && !self.model.global_environment_is_open()
        {
            self.known.insert(symbol, instance);
        }
    }

    pub(crate) fn infer_expression(&self, expression: &Expression) -> Option<KnownInstance> {
        match expression {
            Expression::Parenthese(parenthese) => {
                self.infer_expression(parenthese.inner_expression())
            }
            Expression::TypeCast(cast) => self
                .infer_type(cast.get_type())
                .or_else(|| self.infer_expression(cast.get_expression())),
            Expression::Identifier(identifier) => self.infer_identifier(identifier),
            Expression::Field(field) => {
                self.infer_member(field.get_prefix(), field.get_field().get_name())
            }
            Expression::Index(index) => constant_string(index.get_index())
                .and_then(|key| self.infer_member(index.get_prefix(), &key)),
            Expression::Call(call) => self.infer_call(call),
            Expression::Binary(binary) if binary.operator() == crate::nodes::BinaryOperator::Or => {
                let left = self.infer_expression(binary.left())?;
                let right = self.infer_expression(binary.right())?;
                (left == right).then_some(left)
            }
            _ => None,
        }
    }

    pub(crate) fn infer_prefix(&self, prefix: &Prefix) -> Option<KnownInstance> {
        match prefix {
            Prefix::Identifier(identifier) => self.infer_identifier(identifier),
            Prefix::Field(field) => {
                self.infer_member(field.get_prefix(), field.get_field().get_name())
            }
            Prefix::Index(index) => constant_string(index.get_index())
                .and_then(|key| self.infer_member(index.get_prefix(), &key)),
            Prefix::Call(call) => self.infer_call(call),
            Prefix::Parenthese(parenthese) => self.infer_expression(parenthese.inner_expression()),
            Prefix::TypeInstantiation(_) => None,
        }
    }

    pub(crate) fn infer_identifier(
        &self,
        identifier: &crate::nodes::Identifier,
    ) -> Option<KnownInstance> {
        let symbol = self.model.resolve_identifier(identifier)?;
        if let Some(instance) = self.known.get(&symbol) {
            return Some(instance.clone());
        }

        let root = self.model.try_immutable_alias_root(symbol)?;
        let root = self.model.symbol(root);
        if root.kind != crate::semantic::SymbolKind::Global || root.write_count != 0 {
            return None;
        }

        match root.name.as_str() {
            "game" => Some(KnownInstance::Instance("DataModel".to_owned())),
            "workspace" | "Workspace" => Some(KnownInstance::Instance("Workspace".to_owned())),
            "script" => Some(KnownInstance::Instance("Script".to_owned())),
            name if is_roblox_service(name) => Some(KnownInstance::Service(name.to_owned())),
            _ => None,
        }
    }

    pub(crate) fn infer_type(&self, r#type: &Type) -> Option<KnownInstance> {
        match r#type {
            Type::Name(name) => known_class(name.get_type_name().get_name()),
            Type::Optional(optional) => self.infer_type(optional.get_inner_type()),
            Type::Parenthese(parenthese) => self.infer_type(parenthese.get_inner_type()),
            Type::Union(union) => unify(
                union
                    .iter_types()
                    .filter_map(|r#type| self.infer_type(r#type)),
            ),
            Type::Intersection(intersection) => unify(
                intersection
                    .iter_types()
                    .filter_map(|r#type| self.infer_type(r#type)),
            ),
            _ => None,
        }
    }

    fn infer_member(&self, prefix: &Prefix, property: &str) -> Option<KnownInstance> {
        let receiver = self.infer_prefix(prefix)?;

        match property {
            "LocalPlayer" | "localPlayer" if receiver.is_service("Players") => {
                Some(KnownInstance::Instance("Player".to_owned()))
            }
            "Character" if receiver.is_class("Player") => {
                Some(KnownInstance::Instance("Model".to_owned()))
            }
            "PlayerGui" if receiver.is_class("Player") => {
                Some(KnownInstance::Instance("PlayerGui".to_owned()))
            }
            "Backpack" if receiver.is_class("Player") => {
                Some(KnownInstance::Instance("Backpack".to_owned()))
            }
            "Humanoid" if receiver.is_class("Model") => {
                Some(KnownInstance::Instance("Humanoid".to_owned()))
            }
            "HumanoidRootPart" if receiver.is_class("Model") => {
                Some(KnownInstance::Instance("BasePart".to_owned()))
            }
            "CurrentCamera" if receiver.is_camera_owner() => {
                Some(KnownInstance::Instance("Camera".to_owned()))
            }
            "Camera" if receiver.is_class("Workspace") => {
                Some(KnownInstance::Instance("Camera".to_owned()))
            }
            "Parent" if receiver.is_any_instance() => {
                Some(KnownInstance::Instance("Instance".to_owned()))
            }
            "workspace" | "Workspace" if receiver.is_data_model() => {
                Some(KnownInstance::Instance("Workspace".to_owned()))
            }
            "Terrain" if receiver.is_class("Workspace") => {
                Some(KnownInstance::Instance("Terrain".to_owned()))
            }
            "PrimaryPart" if receiver.is_class("Model") || receiver.is_class("WorldModel") => {
                Some(KnownInstance::Instance("BasePart".to_owned()))
            }
            service if receiver.is_data_model() => {
                canonical_service_name(service).map(KnownInstance::Service)
            }
            child
                if receiver.is_any_instance()
                    && !receiver.is_data_model()
                    && !child.starts_with('_')
                    && !is_roblox_api_property(child)
                    && !is_roblox_api_method(child)
                    && !is_roblox_api_event(child) =>
            {
                Some(KnownInstance::Instance("Instance".to_owned()))
            }
            _ => None,
        }
    }

    fn infer_call(&self, call: &FunctionCall) -> Option<KnownInstance> {
        if let Some((method, prefix)) = method_call_parts(call) {
            let receiver = self.infer_prefix(prefix);
            let name = method.get_name().as_str();
            return match name {
                "GetService" | "FindService" => receiver
                    .filter(KnownInstance::is_data_model)
                    .and_then(|_| single_string_argument(call))
                    .filter(|service| is_roblox_service(service))
                    .map(KnownInstance::Service),
                "FindFirstChild" | "WaitForChild" | "FindFirstAncestor" => receiver
                    .filter(KnownInstance::is_any_instance)
                    .and_then(|_| first_string_argument(call))
                    .map(|_| KnownInstance::Instance("Instance".to_owned())),
                "FindFirstChildOfClass"
                | "FindFirstChildWhichIsA"
                | "FindFirstAncestorOfClass"
                | "FindFirstAncestorWhichIsA" => receiver
                    .filter(KnownInstance::is_any_instance)
                    .and_then(|_| first_string_argument(call))
                    .filter(|class| is_roblox_class(class))
                    .map(KnownInstance::Instance),
                "GetPlayerFromCharacter" | "GetPlayerByUserId" => receiver
                    .filter(|receiver| receiver.is_service("Players"))
                    .map(|_| KnownInstance::Instance("Player".to_owned())),
                "GetMouse" => receiver
                    .filter(|receiver| receiver.is_class("Player"))
                    .map(|_| KnownInstance::Instance("Mouse".to_owned())),
                "GetDataStore" | "GetOrderedDataStore" | "GetGlobalDataStore" => receiver
                    .filter(|receiver| receiver.is_service("DataStoreService"))
                    .map(|_| KnownInstance::Instance("DataStore".to_owned())),
                "Clone" => receiver.filter(KnownInstance::is_any_instance),
                "Create" => receiver
                    .filter(|receiver| receiver.is_service("TweenService"))
                    .map(|_| KnownInstance::Instance("Tween".to_owned())),
                "Wait" => {
                    let (base, event_name) = prefix_member_access(prefix)?;
                    if event_name != "CharacterAdded" {
                        return None;
                    }
                    self.infer_prefix(base)
                        .filter(|receiver| receiver.is_class("Player"))
                        .map(|_| KnownInstance::Instance("Model".to_owned()))
                }
                _ => None,
            };
        }

        if let Prefix::Identifier(identifier) = call.get_prefix() {
            if matches!(identifier.get_name().as_str(), "pairs" | "ipairs")
                && self
                    .model
                    .identifier_resolves_to_global(identifier, identifier.get_name())
            {
                let expression = match call.get_arguments() {
                    Arguments::Tuple(tuple) => tuple.iter_values().next()?,
                    Arguments::String(_) | Arguments::Table(_) => return None,
                };
                return self.infer_expression(expression);
            }
        }

        if let Some((base, member)) = prefix_member_access(call.get_prefix()) {
            let Prefix::Identifier(namespace) = base else {
                return None;
            };
            if member == "new"
                && self
                    .model
                    .identifier_resolves_to_global(namespace, "Instance")
            {
                return single_string_argument(call)
                    .filter(|class| is_roblox_class(class))
                    .map(KnownInstance::Instance);
            }
        }

        None
    }
}

fn known_class(name: &str) -> Option<KnownInstance> {
    if is_roblox_service(name) {
        Some(KnownInstance::Service(name.to_owned()))
    } else {
        is_roblox_class(name).then_some(KnownInstance::Instance(name.to_owned()))
    }
}

fn unify(instances: impl Iterator<Item = KnownInstance>) -> Option<KnownInstance> {
    let mut result = None;
    for instance in instances {
        match &result {
            Some(existing) if existing != &instance => return None,
            Some(_) => {}
            None => result = Some(instance),
        }
    }
    result
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::nodes::Statement;
    use crate::Parser;

    fn infer_first_local_value(code: &str) -> Option<KnownInstance> {
        let (block, model) = Parser::default()
            .luau()
            .parse_analyzed(code)
            .unwrap_or_else(|error| panic!("`{code}` must analyze: {error}"));
        let value = block
            .iter_statements()
            .find_map(|statement| match statement {
                Statement::LocalAssign(assignment) => assignment.iter_values().next().cloned(),
                _ => None,
            })?;
        Tracker::new(&model).infer_expression(&value)
    }

    fn instance(class: &str) -> Option<KnownInstance> {
        Some(KnownInstance::Instance(class.to_owned()))
    }

    #[test]
    fn tracks_workspace_terrain_primary_parts_clones_and_tweens() {
        for (code, expected) in [
            ("local probe = game.workspace", instance("Workspace")),
            ("local probe = workspace.Terrain", instance("Terrain")),
            (
                "local probe = game:GetService(\"Players\").localPlayer",
                instance("Player"),
            ),
            (
                "local probe = game[\"Run Service\"]",
                Some(KnownInstance::Service("RunService".to_owned())),
            ),
            (
                "local probe = game[\"Players\"][\"LocalPlayer\"]",
                instance("Player"),
            ),
            ("local probe = Instance[\"new\"](\"Part\")", instance("Part")),
            (
                "local probe = game:GetService(\"Workspace\"):FindFirstChildOfClass(\"Model\").PrimaryPart",
                instance("BasePart"),
            ),
            (
                "local probe = game:GetService(\"Workspace\"):FindFirstChildOfClass(\"WorldModel\").PrimaryPart",
                instance("BasePart"),
            ),
            ("local probe = workspace:Clone()", instance("Workspace")),
            (
                "local probe = game:GetService(\"TweenService\"):Create(ui, info, goal)",
                instance("Tween"),
            ),
        ] {
            assert_eq!(infer_first_local_value(code), expected, "`{code}`");
        }
    }

    #[test]
    fn typed_services_resolve_to_services_while_classes_still_match() {
        assert_eq!(
            known_class("UserInputService"),
            Some(KnownInstance::Service("UserInputService".to_owned()))
        );
        assert_eq!(
            known_class("Players"),
            Some(KnownInstance::Service("Players".to_owned()))
        );
        let workspace = known_class("Workspace").expect("Workspace must be known");
        assert_eq!(workspace, KnownInstance::Service("Workspace".to_owned()));
        assert!(workspace.is_class("Workspace"));
        assert_eq!(known_class("Part"), instance("Part"));
        assert_eq!(known_class("DataModel"), instance("DataModel"));
        assert_eq!(known_class("NotAClass"), None);
    }

    #[test]
    fn plain_group_and_product_tables_are_not_tracked() {
        for code in [
            "local probe = game:GetService(\"GroupService\"):GetGroupInfoAsync(group)",
            "local probe = game:GetService(\"MarketplaceService\"):GetProductInfo(id)",
        ] {
            assert_eq!(infer_first_local_value(code), None, "`{code}`");
        }
    }
}
