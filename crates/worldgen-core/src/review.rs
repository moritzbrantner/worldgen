//! Candidates, accepted artifacts and scoped regeneration (#87).
//!
//! Generation never replaces accepted output. A [`ReviewLedger`] records the
//! fingerprint each accepted artifact was generated from, and whether it is
//! locked. [`plan_regeneration`] compares those with the current seed tree and
//! offers candidates only inside the requested scope; nothing changes until
//! the author accepts a candidate with [`ReviewLedger::accept`], which refuses
//! a locked artifact until it is explicitly unlocked.

use std::{collections::BTreeMap, error::Error, fmt};

use serde::{Deserialize, Serialize};

use crate::seeds::{ArtifactKey, Fingerprint, Layer, SeedSpecError, SeedTree};

/// Format version of [`ReviewLedger`].
pub const REVIEW_LEDGER_VERSION: u32 = 1;

/// One accepted artifact: the inputs it was generated from and whether the
/// author locked it. A lock protects output; it is not a seed pin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcceptedArtifact {
    pub node: String,
    pub layer: Layer,
    pub fingerprint: Fingerprint,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

impl AcceptedArtifact {
    pub fn key(&self) -> ArtifactKey {
        ArtifactKey::new(self.node.clone(), self.layer)
    }
}

/// The saved record of accepted artifacts, sorted by key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewLedger {
    pub version: u32,
    #[serde(default)]
    pub artifacts: Vec<AcceptedArtifact>,
}

impl Default for ReviewLedger {
    fn default() -> Self {
        Self {
            version: REVIEW_LEDGER_VERSION,
            artifacts: Vec::new(),
        }
    }
}

impl ReviewLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rejects an unknown version or a key recorded twice.
    pub fn validate(&self) -> Result<(), ReviewError> {
        if self.version != REVIEW_LEDGER_VERSION {
            return Err(ReviewError::UnsupportedVersion(self.version));
        }
        let mut seen = BTreeMap::new();
        for artifact in &self.artifacts {
            if seen.insert(artifact.key(), ()).is_some() {
                return Err(ReviewError::DuplicateArtifact(artifact.key()));
            }
        }
        Ok(())
    }

    pub fn get(&self, key: &ArtifactKey) -> Option<&AcceptedArtifact> {
        self.artifacts
            .iter()
            .find(|artifact| artifact.node == key.node && artifact.layer == key.layer)
    }

    fn get_mut(&mut self, key: &ArtifactKey) -> Option<&mut AcceptedArtifact> {
        self.artifacts
            .iter_mut()
            .find(|artifact| artifact.node == key.node && artifact.layer == key.layer)
    }

    /// Records a reviewed candidate as the accepted artifact. Refuses a locked
    /// artifact: unlock it first, deliberately.
    pub fn accept(&mut self, candidate: &Candidate) -> Result<(), ReviewError> {
        match self.get_mut(&candidate.key) {
            Some(artifact) if artifact.locked => Err(ReviewError::Locked(candidate.key.clone())),
            Some(artifact) => {
                artifact.fingerprint = candidate.fingerprint;
                Ok(())
            }
            None => {
                self.artifacts.push(AcceptedArtifact {
                    node: candidate.key.node.clone(),
                    layer: candidate.key.layer,
                    fingerprint: candidate.fingerprint,
                    locked: false,
                });
                self.artifacts.sort_by_key(AcceptedArtifact::key);
                Ok(())
            }
        }
    }

    pub fn lock(&mut self, key: &ArtifactKey) -> Result<(), ReviewError> {
        self.set_locked(key, true)
    }

    pub fn unlock(&mut self, key: &ArtifactKey) -> Result<(), ReviewError> {
        self.set_locked(key, false)
    }

    fn set_locked(&mut self, key: &ArtifactKey, locked: bool) -> Result<(), ReviewError> {
        let artifact = self
            .get_mut(key)
            .ok_or_else(|| ReviewError::NotAccepted(key.clone()))?;
        artifact.locked = locked;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewError {
    UnsupportedVersion(u32),
    DuplicateArtifact(ArtifactKey),
    Locked(ArtifactKey),
    NotAccepted(ArtifactKey),
    Spec(SeedSpecError),
}

impl fmt::Display for ReviewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported review ledger version {version}")
            }
            Self::DuplicateArtifact(key) => write!(formatter, "{key} is recorded twice"),
            Self::Locked(key) => write!(formatter, "{key} is locked; unlock it to accept"),
            Self::NotAccepted(key) => write!(formatter, "{key} has no accepted artifact"),
            Self::Spec(error) => error.fmt(formatter),
        }
    }
}

impl Error for ReviewError {}

impl From<SeedSpecError> for ReviewError {
    fn from(error: SeedSpecError) -> Self {
        Self::Spec(error)
    }
}

/// What a regeneration may touch: the named nodes with everything below
/// them, and the named layers. An empty list means all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegenerationScope {
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub layers: Vec<Layer>,
}

/// A proposed artifact, identified by what it is and the inputs it is
/// generated from: the same inputs always name the same candidate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Candidate {
    pub key: ArtifactKey,
    pub fingerprint: Fingerprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactStatus {
    /// Nothing accepted yet.
    New,
    /// The accepted artifact was generated from the current inputs.
    Current,
    /// The inputs changed; the accepted artifact stays until a candidate is reviewed.
    Stale,
    /// The inputs changed under a locked artifact: it is kept, and flagged for
    /// explicit reconciliation.
    LockedConflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub key: ArtifactKey,
    pub status: ArtifactStatus,
    pub fingerprint: Fingerprint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted: Option<Fingerprint>,
    pub locked: bool,
    pub in_scope: bool,
    /// Offered for review when in scope and not current.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate: Option<Candidate>,
}

/// The impact and conflict report of one regeneration request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegenerationPlan {
    /// Every artifact of the tree, sorted by key.
    pub entries: Vec<PlanEntry>,
    /// Accepted artifacts whose node no longer exists; kept in the ledger.
    pub orphaned: Vec<AcceptedArtifact>,
}

impl RegenerationPlan {
    pub fn candidates(&self) -> impl Iterator<Item = &Candidate> {
        self.entries
            .iter()
            .filter_map(|entry| entry.candidate.as_ref())
    }

    /// Artifacts outside the scope whose inputs changed.
    pub fn impacted_outside_scope(&self) -> impl Iterator<Item = &PlanEntry> {
        self.entries.iter().filter(|entry| {
            !entry.in_scope
                && matches!(
                    entry.status,
                    ArtifactStatus::Stale | ArtifactStatus::LockedConflict
                )
        })
    }

    pub fn conflicts(&self) -> impl Iterator<Item = &PlanEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.status == ArtifactStatus::LockedConflict)
    }
}

/// Compares the tree's fingerprints with the ledger and offers candidates
/// inside `scope`. Reads only; it never changes the ledger.
pub fn plan_regeneration(
    tree: &SeedTree,
    ledger: &ReviewLedger,
    scope: &RegenerationScope,
) -> Result<RegenerationPlan, ReviewError> {
    ledger.validate()?;
    let scope_nodes = scope
        .nodes
        .iter()
        .map(|id| tree.node_index(id))
        .collect::<Result<Vec<_>, _>>()?;

    let mut entries = Vec::new();
    for (index, node) in tree.nodes().iter().enumerate() {
        let node_in_scope = scope_nodes.is_empty()
            || scope_nodes
                .iter()
                .any(|ancestor| tree.is_within(index, *ancestor));
        for layer in Layer::ALL {
            let key = ArtifactKey::new(node.id.clone(), layer);
            let fingerprint = tree.fingerprint_of(index, layer);
            let accepted = ledger.get(&key);
            let locked = accepted.is_some_and(|artifact| artifact.locked);
            let status = match accepted {
                None => ArtifactStatus::New,
                Some(artifact) if artifact.fingerprint == fingerprint => ArtifactStatus::Current,
                Some(_) if locked => ArtifactStatus::LockedConflict,
                Some(_) => ArtifactStatus::Stale,
            };
            let in_scope =
                node_in_scope && (scope.layers.is_empty() || scope.layers.contains(&layer));
            let candidate = (in_scope && status != ArtifactStatus::Current).then(|| Candidate {
                key: key.clone(),
                fingerprint,
            });
            entries.push(PlanEntry {
                key,
                status,
                fingerprint,
                accepted: accepted.map(|artifact| artifact.fingerprint),
                locked,
                in_scope,
                candidate,
            });
        }
    }
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    let orphaned = ledger
        .artifacts
        .iter()
        .filter(|artifact| tree.node(&artifact.node).is_none())
        .cloned()
        .collect();
    Ok(RegenerationPlan { entries, orphaned })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImpactChange {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactEntry {
    pub key: ArtifactKey,
    pub change: ImpactChange,
}

/// The artifacts a seed spec edit would affect, before anything is
/// regenerated: every node and layer whose fingerprint differs.
pub fn preview_impact(before: &SeedTree, after: &SeedTree) -> Vec<ImpactEntry> {
    let before = before.fingerprints();
    let after = after.fingerprints();
    let mut impact = Vec::new();
    for (key, fingerprint) in &after {
        match before.get(key) {
            None => impact.push(ImpactEntry {
                key: key.clone(),
                change: ImpactChange::Added,
            }),
            Some(previous) if previous != fingerprint => impact.push(ImpactEntry {
                key: key.clone(),
                change: ImpactChange::Changed,
            }),
            Some(_) => {}
        }
    }
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        impact.push(ImpactEntry {
            key: key.clone(),
            change: ImpactChange::Removed,
        });
    }
    impact.sort_by(|a, b| a.key.cmp(&b.key));
    impact
}
