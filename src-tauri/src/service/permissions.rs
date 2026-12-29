//! Provider approval is separate from permission to sync to a target.
use super::*;
use state::ApiDecision;

pub(super) fn relay_id(key: &str, follow: bool) -> String {
    state::sha(&[b"relay-sync", key.as_bytes(), &[u8::from(follow)]])
}

fn service_key(scope: &str, id: &str, endpoint: &str, revision: &str) -> String {
    state::sha(&[
        b"api-provider",
        scope.as_bytes(),
        id.as_bytes(),
        endpoint_key(endpoint).as_bytes(),
        revision.as_bytes(),
    ])
}

pub(super) fn active_provider(env: &Environment) -> Result<Option<String>> {
    if env.provider != "custom" {
        return Ok(None);
    }
    ensure!(!env.api_revision.is_empty(), "provider_unconfirmed");
    Ok(Some(service_key(
        &CanonicalPaths::from_paths(&env.paths)?.scope(),
        &env.provider_id,
        &env.endpoint,
        &env.api_revision,
    )))
}

pub(super) fn row_key(scope: &str, row: &environment::ProviderRecord) -> Option<String> {
    (row.provider == "custom" && !scope.is_empty() && !row.api_revision.is_empty())
        .then(|| service_key(scope, &row.provider_id, &row.endpoint, &row.api_revision))
}

impl Service {
    pub(super) fn api_choice(&self, key: &str) -> String {
        state::sha(&[b"api-choice", self.choice_nonce.as_bytes(), key.as_bytes()])
    }

    pub(super) fn approved_settings(&self, o: &Observed) -> Result<state::Settings> {
        ensure!(
            o.api
                .as_deref()
                .is_none_or(|key| self.settings.provider_allowed(key)),
            "api_trust_required"
        );
        let mut next = self.settings.clone();
        if !self.trusted(o) {
            next.trusts.push(ListItem {
                id: o.trust.clone(),
                title: trust_title(o),
                api: o.api.clone(),
                ..Default::default()
            });
        }
        if let Some(accounts) = &o.target.accounts {
            next.primary = Some(accounts.primary.clone());
        }
        next.paused = false;
        next.follow_archived = o.target.follow_archived;
        next.last_success = now_text();
        state::preflight(&next)?;
        Ok(next)
    }

    // Legacy v2 titles only narrow the search. Recompute the entire old digest
    // including both identities, directories, endpoint, provider ID and rule.
    // Never replace an attachment or revive revoked consent.
    pub(super) fn reconcile_api(&mut self) -> Result<()> {
        if !self.writable()
            || self.preview.is_some()
            || self.recovery_pending()
            || !self.inventory.readable
            || self.login_save_pending
            || !self.settings.trusts.iter().any(ListItem::legacy_relay)
        {
            return Ok(());
        }
        let (Some(env), Some(scope)) = (&self.last_env, &self.settings.directory_scope) else {
            return Ok(());
        };
        let paths = CanonicalPaths::from_paths(&env.paths)?;
        if &paths.scope() != scope {
            return Ok(());
        }
        let mut ids = BTreeMap::<String, Vec<&Identity>>::new();
        for id in self
            .settings
            .primary
            .iter()
            .chain(&self.settings.last)
            .chain(&env.login)
            .chain(
                self.settings
                    .display_profiles
                    .iter()
                    .chain(self.managed.verified.values())
                    .chain(&self.inventory.stored_accounts)
                    .map(|p| &p.identity),
            )
        {
            let entry = ids.entry(account_label(id)).or_default();
            if !entry.contains(&id) {
                entry.push(id);
            }
        }
        let mut next = self.settings.clone();
        for t in next.trusts.iter_mut().filter(|t| t.legacy_relay()) {
            let Some((_, _, p, a, rule)) = parse_legacy_trust_title(&t.title) else {
                continue;
            };
            let (Some(primary), Some(active)) = (ids.get(&p), ids.get(&a)) else {
                continue;
            };
            let ([primary], [active]) = (primary.as_slice(), active.as_slice()) else {
                continue;
            };
            let mut matching = self.inventory.records.iter().filter(|r| {
                r.provider == "custom"
                    && trust_id_with_canonical(
                        &paths,
                        &r.provider,
                        &r.provider_id,
                        &r.endpoint,
                        primary,
                        active,
                        rule == "follow",
                    ) == t.id
            });
            let Some(row) = matching.next() else { continue };
            let Some(key) = row_key(scope, row) else {
                continue;
            };
            if matching.next().is_some() {
                continue;
            }
            match &t.api {
                // v0.2 bound the target to an exact credential revision.
                Some(saved) if saved == &key && self.settings.provider_allowed(&key) => {}
                // Older grants predate provider approvals. Never override an explicit decision.
                None if matches!(
                    next.api_providers.get(&key),
                    None | Some(ApiDecision::Imported)
                ) =>
                {
                    next.api_providers
                        .insert(key.clone(), ApiDecision::Imported);
                }
                _ => continue,
            }
            t.id = relay_id(&key, rule == "follow");
            t.api = Some(key);
            t.title = endpoint_authority(&row.endpoint_display)
                .chars()
                .take(96)
                .collect();
        }
        let mut seen = BTreeSet::new();
        next.trusts.retain(|t| seen.insert(t.id.clone()));
        next.prune_profiles();
        if next != self.settings {
            state::save(&self.app_dir, &next)?;
            self.settings = next;
            self.last_mark = None;
            if self.message == "target_unconfirmed"
                && self.observed.as_ref().is_some_and(|o| self.trusted(o))
            {
                self.message = "refreshed".into();
            }
            self.sync_snapshot();
        }
        Ok(())
    }

    pub(super) fn change_provider(&mut self, choice: &str, grant: bool) -> Result<()> {
        ensure!(self.writable(), "readonly");
        ensure!(self.preview.is_none(), "preview_changed");
        ensure!(!self.recovery_pending(), "recovery_needed");
        ensure!(
            self.snapshot
                .catalog
                .providers
                .iter()
                .any(|r| r.key == choice
                    && r.trusted != grant
                    && (!grant || (r.available && r.current))),
            "target_changed"
        );
        let paths = self.preference_paths()?;
        let scope = CanonicalPaths::from_paths(&paths)?.scope();
        ensure!(
            self.settings.directory_scope.as_ref() == Some(&scope),
            "target_changed"
        );
        let inventory = environment::provider_inventory(&paths.cc);
        let mut matching = inventory
            .records
            .iter()
            .filter_map(|r| row_key(&scope, r))
            .filter(|k| self.api_choice(k) == choice);
        let key = matching.next().ok_or_else(|| anyhow!("target_changed"))?;
        ensure!(
            inventory.readable
                && matching.next().is_none()
                && self.settings.provider_allowed(&key) != grant,
            "target_changed"
        );
        if grant {
            ensure!(
                !self.snapshot.catalog.migration_failed,
                "settings_write_failed"
            );
            let env = self.detect_env_ro()?;
            ensure!(
                active_provider(&env)?.as_ref() == Some(&key),
                "target_changed"
            );
        }
        self.poll_backup()?;
        ensure!(!self.recovery_pending(), "recovery_needed");
        let mut next = self.settings.clone();
        if grant {
            next.api_providers.insert(key, ApiDecision::Approved);
        } else {
            next.trusts.retain(|t| t.api.as_ref() != Some(&key));
            next.prune_profiles();
            if self
                .observed
                .as_ref()
                .is_some_and(|o| o.api.as_ref() == Some(&key))
            {
                next.paused = true;
            }
            next.api_providers.insert(key, ApiDecision::Revoked);
        }
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.clear_scan();
        self.last_mark = None;
        self.message = if grant { "api_trusted" } else { "api_revoked" }.into();
        self.sync_snapshot();
        Ok(())
    }
}
