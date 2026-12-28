//! Provider approval, exact ownership grants and directed account transfers.
use super::*;
use state::ApiDecision;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Consent {
    Sync,
    Ownership,
    Transfer,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransferReview {
    pub from: String,
    pub to: String,
    pub count: usize,
    pub reusable: bool,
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

fn transfer_label(pair: &[String; 2]) -> String {
    account_label(&Identity {
        user: pair[0].clone(),
        account: pair[1].clone(),
    })
}

fn pending(
    plan: &Plan,
    o: &Observed,
    settings: &state::Settings,
) -> BTreeMap<String, TransferReview> {
    let prior = settings
        .trusts
        .iter()
        .find(|t| t.id == o.trust && t.api == o.api);
    let mut reviews = BTreeMap::new();
    // Transfer is already unique per (thread, from, to) across index and segments.
    for change in &plan.transfers {
        let reusable = change
            .from
            .iter()
            .chain(&change.to)
            .all(|s| !s.trim().is_empty() && !s.contains('\0'));
        let key = state::sha(&[
            b"transfer",
            o.trust.as_bytes(),
            o.api.as_deref().unwrap_or_default().as_bytes(),
            change.from[0].as_bytes(),
            change.from[1].as_bytes(),
            change.to[0].as_bytes(),
            change.to[1].as_bytes(),
        ]);
        if reusable && prior.is_some_and(|t| t.transfers.contains(&key)) {
            continue;
        }
        reviews
            .entry(key)
            .or_insert_with(|| TransferReview {
                from: if reusable {
                    transfer_label(&change.from)
                } else {
                    String::new()
                },
                to: transfer_label(&change.to),
                count: 0,
                reusable,
            })
            .count += 1;
    }
    reviews
}

impl Service {
    pub(super) fn api_choice(&self, key: &str) -> String {
        state::sha(&[b"api-choice", self.choice_nonce.as_bytes(), key.as_bytes()])
    }

    pub(super) fn sync_counts(&self, plan: &Plan, o: &Observed) -> Counts {
        let mut stats = Counts::for_sync(plan, &o.env.paths);
        stats.transfers = pending(plan, o, &self.settings).into_values().collect();
        stats
    }

    pub(super) fn approved_settings(
        &self,
        plan: &Plan,
        o: &Observed,
        consent: Consent,
    ) -> Result<state::Settings> {
        ensure!(
            o.api
                .as_deref()
                .is_none_or(|key| self.settings.provider_allowed(key)),
            "api_trust_required"
        );
        let pending = pending(plan, o, &self.settings);
        if pending.is_empty() {
            ensure!(consent == Consent::Sync, "preview_changed");
        } else if !self.trusted(o) {
            ensure!(consent == Consent::Ownership, "ownership_required");
        } else {
            ensure!(consent == Consent::Transfer, "transfer_required");
        }
        let mut next = self.settings.clone();
        let item = ListItem {
            id: o.trust.clone(),
            title: trust_title(o),
            api: o.api.clone(),
            ..Default::default()
        };
        let grant = if let Some(t) = next.trusts.iter_mut().find(|t| t.id == o.trust) {
            // A changed credential may reuse the old v2 ID, never its permissions.
            if t.api != o.api {
                *t = item;
            }
            t
        } else {
            next.trusts.push(item);
            next.trusts.last_mut().expect("just inserted")
        };
        if consent == Consent::Transfer {
            grant.transfers.extend(
                pending
                    .into_iter()
                    .filter_map(|(key, v)| v.reusable.then_some(key)),
            );
        }
        next.primary = Some(o.target.primary.clone());
        next.paused = consent == Consent::Ownership;
        next.follow_archived = o.target.follow_archived;
        if consent != Consent::Ownership {
            next.last_success = now_text();
        }
        state::preflight(&next)?;
        Ok(next)
    }

    // Legacy v2 titles only narrow the search. Recompute the entire old digest
    // including both identities, directories, endpoint, provider ID and rule.
    // Never infer transfers, replace an attachment, or revive revoked consent.
    pub(super) fn reconcile_api(&mut self) -> Result<()> {
        if !self.writable()
            || self.preview.is_some()
            || self.recovery_pending()
            || !self.inventory.readable
            || self.login_save_pending
            || self.settings.primary.is_none()
            || !self
                .settings
                .trusts
                .iter()
                .any(|t| t.api.is_none() && t.title.starts_with("v2 · custom · "))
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
        for t in next.trusts.iter_mut().filter(|t| t.api.is_none()) {
            let Some((provider, _, p, a, rule)) = parse_legacy_trust_title(&t.title) else {
                continue;
            };
            if provider != "custom" {
                continue;
            }
            let (Some(primary), Some(active)) = (ids.get(&p), ids.get(&a)) else {
                continue;
            };
            let ([primary], [active]) = (primary.as_slice(), active.as_slice()) else {
                continue;
            };
            let target = Target {
                provider,
                primary: (*primary).clone(),
                active: (*active).clone(),
                follow_archived: rule == "follow",
            };
            let mut matching = self.inventory.records.iter().filter(|r| {
                r.provider == "custom"
                    && trust_id_with_canonical(
                        &paths,
                        &r.provider,
                        &r.provider_id,
                        &r.endpoint,
                        &target,
                    ) == t.id
            });
            let Some(row) = matching.next() else { continue };
            let Some(key) = row_key(scope, row) else {
                continue;
            };
            if matching.next().is_some()
                || !matches!(
                    next.api_providers.get(&key),
                    None | Some(ApiDecision::Imported)
                )
            {
                continue;
            }
            next.api_providers
                .insert(key.clone(), ApiDecision::Imported);
            t.api = Some(key);
            t.transfers.clear();
        }
        if next != self.settings {
            state::save(&self.app_dir, &next)?;
            self.settings = next;
            self.last_mark = None;
            self.sync_snapshot();
        }
        Ok(())
    }

    pub(super) fn revoke_transfers(&mut self, id: &str) -> Result<()> {
        ensure!(self.preview.is_none(), "preview_changed");
        ensure!(self.writable(), "readonly");
        ensure!(!self.recovery_pending(), "recovery_needed");
        let mut next = self.settings.clone();
        let grant = next
            .trusts
            .iter_mut()
            .find(|t| t.id == id && !t.transfers.is_empty())
            .ok_or_else(|| anyhow!("trust_not_found"))?;
        grant.transfers.clear();
        if self
            .observed
            .as_ref()
            .is_some_and(|o| o.trust == id && o.api == grant.api)
        {
            next.paused = true;
        }
        state::save(&self.app_dir, &next)?;
        self.settings = next;
        self.last_mark = None;
        self.clear_scan();
        self.message = "transfers_revoked".into();
        self.sync_snapshot();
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
