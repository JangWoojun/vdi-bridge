use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Work,
    Relay,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    Staged,
    WorkingTree,
    CommitRange,
    SinceSync,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub new_files: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blob {
    pub sha256: String,
    pub bytes: u64,
    pub mode: u32,
}
pub type Snapshot = BTreeMap<String, Blob>;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub path: String,
    pub before: Option<Blob>,
    pub after: Option<Blob>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Patch,
    Files,
    Receipt,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    pub package: String,
    pub manifest_sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trees {
    pub base: String,
    pub target: String,
    pub peer: String,
    pub imported: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<Trees>,
    pub version: u8,
    pub kind: Kind,
    pub project: String,
    pub sender: String,
    pub recipient: String,
    pub id: String,
    pub created: u64,
    pub scope: String,
    pub range: Range,
    pub selection: Selection,
    pub anchor: String,
    pub epoch: i64,
    pub base: String,
    pub target: String,
    pub files: Vec<Change>,
    pub bytes: u64,
    pub payload_sha256: String,
    pub receipt: Option<Ack>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetEnv {
    VdiTerminal,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    Clipboard,
    File,
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub target_env: TargetEnv,
    pub delivery_mode: DeliveryMode,
    pub relay_peer: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct InitialSettings {
    pub target_env: Option<TargetEnv>,
    pub delivery_mode: Option<DeliveryMode>,
    pub relay_peer: Option<String>,
}
