mod channel;
mod engine;
mod install;
mod migration;
mod properties;
mod schema;
mod source;
mod tfg;

pub use channel::{load_patch_channel, PatchChannel, PatchChannelRelease, ResolvedPatchChannel};
pub use engine::{
    apply_manifest, apply_reviewed_manifest, load_manifest, plan_manifest, read_state, ApplyResult, PatchPlan,
    PatchProgress, PatchProgressPhase, PatchState, PlanItem, ProgressCallback,
};
pub use schema::{Artifact, LauncherRequirements, Operation, PatchManifest, Target};
pub use tfg::{resolve_tfg_patch, TfgResolvedMod, TfgResolvedPatch};

pub use install::{install_client, plan_client_install, plan_client_install_in_parent, FreshInstallPlan, FreshInstallResult};

pub mod stardew;
pub mod snapshots;
