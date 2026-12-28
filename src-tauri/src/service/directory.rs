//! Local discovery is display-only. The live route remains the sole input to sync.
use super::*;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountChoice {
    pub key: String,
    pub label: String,
    pub name: String,
    pub email: String,
    pub current: bool,
    pub primary: bool,
    pub trusted: bool,
    pub selectable: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiChoice {
    pub key: String,
    pub name: String,
    pub endpoint: String,
    pub current: bool,
    pub trusted: bool,
    pub available: bool,
    pub authorized: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Catalog {
    pub accounts: Vec<AccountChoice>,
    pub providers: Vec<ApiChoice>,
    pub incomplete: bool,
    #[serde(default, rename = "migrationFailed")]
    pub migration_failed: bool,
}
impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalog")
            .field("accounts", &self.accounts.len())
            .field("providers", &self.providers.len())
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustOrder {
    before: Vec<String>,
    after: Vec<String>,
}

fn selection_key(scope: &str, identity: &Identity) -> String {
    state::sha(&[
        b"primary-choice",
        scope.as_bytes(),
        identity.user.as_bytes(),
        identity.account.as_bytes(),
    ])
}

// Only the primary preference can cross the v1 boundary. Never translate grants.
pub(super) fn legacy_primary(home: &Path, old: &state::Settings) -> Option<(Identity, String)> {
    let primary = old.primary.as_ref()?;
    let locations =
        environment::preference_paths(home, old.home.as_deref(), old.cc.as_deref()).ok()?;
    let paths = CanonicalPaths::from_paths(&locations).ok()?;
    let scope = state::scoped_sha(
        b"CodexProviderSync/v1",
        &[
            b"directory-scope",
            paths.home.as_bytes(),
            paths.sqlite.as_bytes(),
            paths.cc.as_bytes(),
        ],
    );
    if old.directory_scope.as_deref()? != scope {
        return None;
    }
    let found = environment::detect(home, old.home.as_deref(), old.cc.as_deref())
        .is_ok_and(|e| e.paths == locations && e.login.as_ref() == Some(primary))
        || environment::managed_directory(&home.join(".cc-switch"))
            .is_ok_and(|rows| rows.verified.values().any(|p| p.identity == *primary))
        || environment::provider_inventory(&locations.cc)
            .stored_accounts
            .iter()
            .any(|p| p.identity == *primary);
    found.then(|| (primary.clone(), paths.scope()))
}

impl Service {
    pub(super) fn refresh_catalog(&mut self, force: bool) {
        let cc = self
            .paths
            .as_ref()
            .map(|p| p.cc.clone())
            .unwrap_or_else(|| self.default_paths().cc);
        if force {
            self.known_providers_stamp = None;
        }
        self.refresh_known_providers(&cc);
        let device = self.user_home.join(".cc-switch");
        let stamp = file_stamp(&device.join(environment::MANAGED_ACCOUNTS));
        if force
            || self.managed_stamp != stamp
            || (stamp.is_none()
                && (!self.managed.verified.is_empty()
                    || !self.managed.pending.is_empty()
                    || self.managed_error))
        {
            let records = environment::managed_directory(&device);
            self.managed_error = records.is_err();
            self.managed = records.unwrap_or_default();
            self.managed_stamp = stamp;
            self.update_trusted_profiles();
        }
        let migration_failed = self.reconcile_api().is_err();
        self.snapshot.catalog = self.build_catalog();
        self.snapshot.catalog.migration_failed = migration_failed;
    }

    // Only match the exact provider, endpoint, archive rule and both full identities.
    fn catalog_trust(
        &self,
        paths: &CanonicalPaths,
        row: &environment::ProviderRecord,
        active: &Identity,
    ) -> bool {
        let Some(primary) = self.settings.primary.as_ref() else {
            return false;
        };
        if self.settings.trusts.is_empty() {
            return false;
        }
        let target = Target {
            primary: primary.clone(),
            active: active.clone(),
            provider: row.provider.clone(),
            follow_archived: self.settings.follow_archived,
        };
        let id = trust_id_with_canonical(
            paths,
            &row.provider,
            &row.provider_id,
            &row.endpoint,
            &target,
        );
        let key = permissions::row_key(&paths.scope(), row);
        self.settings
            .trusts
            .iter()
            .any(|item| item.id == id && item.api == key)
    }

    pub(super) fn preference_paths(&self) -> Result<Paths> {
        environment::preference_paths(
            &self.user_home,
            self.settings.home.as_deref(),
            self.settings.cc.as_deref(),
        )
    }

    fn build_catalog(&self) -> Catalog {
        let mut catalog = Catalog {
            incomplete: self.managed_error || !self.inventory.readable,
            ..Default::default()
        };
        let env = self.last_env.as_ref();
        let paths = env
            .map(|e| e.paths.clone())
            .or_else(|| self.preference_paths().ok())
            .and_then(|p| CanonicalPaths::from_paths(&p).ok())
            .filter(|p| {
                self.settings
                    .directory_scope
                    .as_ref()
                    .map_or(self.settings.primary.is_none(), |old| old == &p.scope())
            });
        let scope = paths
            .as_ref()
            .map(CanonicalPaths::scope)
            .unwrap_or_default();
        let official = env.filter(|e| e.provider == "openai");
        let current = official.and_then(|e| e.login.as_ref());
        let primary = self.settings.primary.as_ref();
        let mut unique = BTreeSet::new();
        let login = current.zip(official).map(|(id, e)| {
            let managed = self.managed.verified.values().find(|p| &p.identity == id);
            SeenProfile {
                identity: id.clone(),
                name: e.name.clone().unwrap_or_default(),
                email: e.email.clone().unwrap_or_default(),
            }
            .with_fallback(managed.map(std::slice::from_ref).unwrap_or_default())
            .with_fallback(&self.inventory.stored_accounts)
            .with_fallback(&self.settings.display_profiles)
        });
        let mut identities = Vec::new();
        for p in login
            .iter()
            .chain(self.managed.verified.values())
            .chain(self.inventory.stored_accounts.iter())
        {
            let identity = &p.identity;
            let key = selection_key(&scope, identity);
            if !unique.insert(key.clone()) {
                continue;
            }
            identities.push(identity);
            let is_current = current == Some(identity);
            let trusted = paths.as_ref().is_some_and(|paths| {
                self.inventory.records.iter().any(|r| {
                    if r.provider != "openai" {
                        return false;
                    }
                    let matches_account = if is_current {
                        official.is_some_and(|e| e.provider_id == r.provider_id)
                    } else {
                        r.managed_account_id.as_ref().is_none_or(|id| {
                            self.managed
                                .verified
                                .get(id)
                                .is_some_and(|p| p.identity == *identity)
                        })
                    };
                    matches_account && self.catalog_trust(paths, r, identity)
                })
            });
            catalog.accounts.push(AccountChoice {
                key,
                label: account_label(identity),
                name: p.name.clone(),
                email: p.email.clone(),
                primary: primary == Some(identity),
                current: is_current,
                trusted,
                selectable: paths.is_some(),
            });
        }
        // A known primary can outlive its CC Switch entry. Keep it visible without
        // making a cached identity eligible for a new selection.
        if let Some(id) = primary.filter(|id| !identities.contains(id)) {
            let profile = self
                .settings
                .display_profiles
                .iter()
                .find(|p| p.identity == *id);
            catalog.accounts.push(AccountChoice {
                key: selection_key(&scope, id),
                label: account_label(id),
                primary: true,
                name: profile.map(|p| p.name.clone()).unwrap_or_default(),
                email: profile.map(|p| p.email.clone()).unwrap_or_default(),
                ..Default::default()
            });
        }
        for (slot, email) in &self.managed.pending {
            catalog.accounts.push(AccountChoice {
                key: state::sha(&[b"unverified-slot", slot.as_bytes()]),
                email: email.clone(),
                ..Default::default()
            });
        }
        let active = env
            .and_then(|e| e.login.as_ref())
            .or(self.settings.last.as_ref())
            .or(primary);
        for r in self
            .inventory
            .records
            .iter()
            .filter(|p| p.provider == "custom")
        {
            let current = env.is_some_and(|e| {
                e.provider == "custom"
                    && e.provider_id == r.provider_id
                    && e.endpoint == r.endpoint
                    && e.api_revision == r.api_revision
            });
            let key = permissions::row_key(&scope, r);
            let trusted = key
                .as_deref()
                .is_some_and(|k| self.settings.provider_allowed(k));
            let authorized = trusted
                && paths
                    .as_ref()
                    .zip(active)
                    .is_some_and(|(paths, id)| self.catalog_trust(paths, r, id));
            catalog.providers.push(ApiChoice {
                key: self.api_choice(key.as_deref().unwrap_or(&r.provider_id)),
                authorized,
                name: r.provider_name.clone().unwrap_or_default(),
                endpoint: r.endpoint_display.clone(),
                current,
                trusted,
                available: true,
            });
        }
        for (id, name) in &self.inventory.unavailable {
            catalog.providers.push(ApiChoice {
                key: state::sha(&[b"api-choice", id.as_bytes()]),
                name: name.clone().unwrap_or_default(),
                ..Default::default()
            });
        }
        catalog
    }

    pub(super) fn select_primary(&mut self, key: &str) -> Result<()> {
        ensure!(self.preview.is_none(), "preview_changed");
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(self.writable(), "readonly");
        ensure!(
            self.snapshot
                .catalog
                .accounts
                .iter()
                .any(|p| p.key == key && p.selectable && !p.primary),
            "account_changed"
        );
        // Do not call detect_env here: it can update the last login, reset settings
        // or switch paths. Never turn an old catalog key into consent in a new scope.
        let route = self.detect_env_ro();
        let env = route.as_ref().ok();
        let paths = if let Some(e) = env {
            e.paths.clone()
        } else {
            self.preference_paths()?
        };
        let scope = CanonicalPaths::from_paths(&paths)?.scope();
        ensure!(
            self.settings
                .directory_scope
                .as_ref()
                .map_or(self.settings.primary.is_none(), |saved| saved == &scope)
                && self
                    .last_env
                    .as_ref()
                    .is_none_or(|old| env.is_some_and(|e| same_verified_env(old, e))),
            "target_changed"
        );
        let managed =
            environment::managed_directory(&self.user_home.join(".cc-switch")).unwrap_or_default();
        let providers = environment::provider_inventory(&paths.cc);
        let login = env
            .filter(|e| e.provider == "openai")
            .and_then(|e| e.login.as_ref());
        let identity = managed
            .verified
            .values()
            .chain(providers.stored_accounts.iter())
            .map(|p| &p.identity)
            .chain(login)
            .find(|id| selection_key(&scope, id) == key)
            .cloned()
            .ok_or_else(|| anyhow!("account_changed"))?;
        ensure!(
            self.settings.primary.as_ref() != Some(&identity),
            "account_changed"
        );
        let info = storage::inspect_limits(
            Store::new(&paths, &self.app_dir),
            self.settings.retention,
            self.settings.retention_count,
        )?;
        ensure!(
            info.token.is_empty() && !is_recovery(&info.recovery),
            "recovery_needed"
        );
        let mut next = self.settings.clone();
        next.directory_scope = Some(scope);
        next.primary = Some(identity);
        next.paused = true;
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.backup = info;
        self.paths = Some(paths);
        self.last_env = env.cloned();
        self.error = route.err().map(|e| safe_error(&e));
        self.stats = Counts::default();
        self.clear_view();
        self.message = "primary_selected".into();
        self.sync_snapshot();
        Ok(())
    }

    pub(super) fn order_trusts(&mut self, value: &str) -> Result<()> {
        ensure!(self.preview.is_none(), "preview_changed");
        ensure!(!self.recovery_pending(), "recovery_needed");
        let order: TrustOrder =
            serde_json::from_str(value).map_err(|_| anyhow!("invalid_request"))?;
        let current = &self.settings.trusts;
        ensure!(
            current.iter().map(|t| &t.id).eq(order.before.iter()),
            "order_changed"
        );
        ensure!(
            current.len() >= 2 && current.len() == order.after.len(),
            "invalid_request"
        );
        let mut records: BTreeMap<_, _> = current.iter().map(|item| (&item.id, item)).collect();
        ensure!(records.len() == current.len(), "invalid_request");
        let mut next = self.settings.clone();
        next.trusts = order
            .after
            .iter()
            .map(|id| {
                records
                    .remove(id)
                    .cloned()
                    .ok_or_else(|| anyhow!("invalid_request"))
            })
            .collect::<Result<_>>()?;
        if next.trusts != self.settings.trusts {
            state::save(&self.app_dir, &next)?;
            self.settings = next;
        }
        let positions: BTreeMap<_, _> = order
            .after
            .iter()
            .enumerate()
            .map(|(index, key)| (key, index))
            .collect();
        self.snapshot
            .trusts
            .sort_by_key(|row| positions.get(&row.id).copied());
        Ok(())
    }
}
