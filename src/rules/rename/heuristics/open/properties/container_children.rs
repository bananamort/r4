//! Dot/bracket child reads on Roblox container instances (`script`,
//! `ReplicatedStorage`, `ServerStorage`, `ServerScriptService`, etc.), aligned
//! with `:WaitForChild(...)` bare child names.

use super::super::super::tracker::KnownInstance;
use super::super::super::{plain, CandidateMatch, CandidateOrigin, NameKind};

const CONTAINER_CLASSES: &[&str] = &[
    "Script",
    "LocalScript",
    "ModuleScript",
    "ReplicatedStorage",
    "ServerStorage",
    "ServerScriptService",
    "StarterGui",
    "StarterPack",
    "StarterPlayer",
    "ReplicatedFirst",
    "SoundService",
    "Lighting",
    "Chat",
];

pub(super) fn match_member(instance: &KnownInstance, property: &str) -> Option<CandidateMatch> {
    let class = instance.class()?;
    CONTAINER_CLASSES.contains(&class).then(|| {
        plain(
            property.to_owned(),
            CandidateOrigin::OpenString,
            NameKind::Default,
        )
    })
}
