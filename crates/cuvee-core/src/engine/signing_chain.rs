//! The chain a job signs with, and the bottles that still trust an earlier
//! one: after the key was lost, as a Keychain reset loses it, the next job
//! makes a new chain, and every bottle that trusted Cuvee's earlier root is
//! moved to the new one in that job, ticked or not.

use std::path::Path;

use x509_cert::Certificate;

use super::Engine;
use crate::bottle;
use crate::crossover::{self, not_writable};
use crate::error::Result;
use crate::jobs::{self, JobSink};
use crate::report::Outcome;
use crate::signing::{self, KeyStore, Origin, SigningIdentity};

/// Logged when a job made a chain while an earlier one was kept: the key
/// that signed it was gone.
pub(crate) const NEW_SIGNING_KEY: &str =
    "Made a new signing key: the one Cuvee signed with before was gone";

impl Engine {
    /// The chain kept with its key in `store`, or a new one, as
    /// [`signing::load_or_create`] gives it; then every bottle in the bottle
    /// folder that still trusts an earlier root this engine added is made
    /// to trust this chain's root instead.
    ///
    /// The bottles are found by what they trust, not by whether this call
    /// made the chain, so a job that stopped halfway leaves the rest for
    /// the next one. A bottle whose Wine runs, or whose files cannot be
    /// written, is left as it is and named in the log.
    pub(crate) fn signing_chain(
        &self,
        store: &dyn KeyStore,
        sink: &dyn JobSink,
    ) -> Result<SigningIdentity> {
        let dir = self.paths.signing();
        let had_chain = signing::kept_root(&dir).is_some();
        let (chain, origin) = signing::load_or_create(&dir, store)?;
        if had_chain && origin == Origin::Created {
            sink.log(NEW_SIGNING_KEY);
        }
        self.trust_current_root(chain.root(), sink);
        Ok(chain)
    }

    /// True when a signing chain is kept: a build that shares the release's
    /// key then must not make one of its own.
    pub fn has_signing_chain(&self) -> bool {
        signing::kept_root(&self.paths.signing()).is_some()
    }

    /// Moves every bottle in the bottle folder that trusts an earlier root
    /// of this engine to `root`.
    fn trust_current_root(&self, root: &Certificate, sink: &dyn JobSink) {
        let folder = self.bottle_dir();
        let dirs = match bottle::dirs(&folder) {
            Ok(dirs) => dirs,
            Err(e) => {
                sink.log(&format!(
                    "Bottles in {} could not be checked for an earlier signing key: {e}",
                    folder.display()
                ));
                return;
            }
        };
        for dir in dirs {
            self.trust_current_root_in(&dir, root, sink);
        }
    }

    fn trust_current_root_in(&self, dir: &Path, root: &Certificate, sink: &dyn JobSink) {
        let (trust, _) = self.bottle_mirror(dir);
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let prefix = jobs::bottle_prefix(&name);
        match trust.trusts_earlier(root) {
            Ok(true) => {}
            Ok(false) => return,
            Err(reason) => {
                sink.log(&format!(
                    "{prefix}could not check which signing key it trusts: {reason}"
                ));
                return;
            }
        }
        let mut blockers = crossover::wine_in(self.processes.as_ref(), dir);
        blockers.extend(not_writable(
            &[trust.user_reg.clone(), trust.added_record.clone()],
            &[],
        ));
        if !blockers.is_empty() {
            let reasons: Vec<String> = blockers.iter().map(ToString::to_string).collect();
            sink.log(&format!(
                "{prefix}still trusts an earlier Cuvee signing key, left until the next Apply: {}",
                reasons.join("; ")
            ));
            return;
        }
        match trust.set(root).outcome {
            Outcome::Failed { reason } => sink.log(&format!(
                "{prefix}could not trust Cuvee's new signing key: {reason}"
            )),
            _ => sink.log(&format!(
                "{prefix}now trusts Cuvee's new signing key in place of the earlier one"
            )),
        }
    }
}

#[cfg(test)]
mod tests;
