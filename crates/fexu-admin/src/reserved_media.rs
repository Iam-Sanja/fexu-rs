//! Opt-in reserved media updates for custom admin handlers.

use crate::{audit, http, registry::redact, AdminRegistry};
use fexu_auth::{AppState, AuthUser};
use fexu_core::FexuError;
use fexu_forms::{finish_reserved_media, ReservedMediaFinishError};
use fexu_storage::{
    BoundMedia, DetachedMediaPolicy, ReferenceLedger, ReferencedCommitReport, Storage, UploadPlan,
};
use serde_json::{Map, Value};
use uuid::Uuid;

#[derive(Debug)]
pub enum AdminMediaError {
    Access(FexuError),
    Save(ReservedMediaFinishError<FexuError>),
}

/// Update a registered admin model with a validated reserved media plan.
///
/// The caller must authenticate the session and verify CSRF before calling.
/// The ledger must use the same database as state and the original storage
/// namespace. Project actual complete row bindings, including absent fields.
/// The payload builder must write the proposed bindings and only authorized
/// fields. All other writers must cooperate; built-in routes are unchanged.
/// Cleanup requires independently authorized deletion and settled writes.
#[allow(clippy::too_many_arguments)]
pub async fn update_reserved_admin_media<S, P, F>(
    state: &AppState,
    registry: &AdminRegistry,
    user: &AuthUser,
    model_key: &str,
    id: Uuid,
    plan: UploadPlan,
    storage: &S,
    ledger: &ReferenceLedger,
    now: i64,
    ttl: i64,
    policy: DetachedMediaPolicy,
    project: P,
    payload: F,
) -> Result<(Value, ReferencedCommitReport), AdminMediaError>
where
    S: Storage + ?Sized,
    P: Fn(&Value) -> Vec<BoundMedia>,
    F: FnOnce(&Value, &[BoundMedia]) -> Result<Map<String, Value>, FexuError>,
{
    if !user.is_active || !user.is_staff || !registry.sealed() {
        return Err(AdminMediaError::Access(FexuError::Forbidden));
    }
    let model = registry
        .find(model_key)
        .ok_or(AdminMediaError::Access(FexuError::NotFound))?;
    http::gate(state, registry, user, model.as_ref(), "update")
        .await
        .map_err(AdminMediaError::Access)?;
    let scope = http::access_scope(model.as_ref(), user, true);
    finish_reserved_media(
        plan,
        storage,
        ledger,
        now,
        ttl,
        policy,
        async |tx, previous, bound| {
            model.lock_in(tx, id, &scope).await?;
            let current = model
                .read_in(tx, id, &scope)
                .await?
                .ok_or(FexuError::NotFound)?;
            if model.policy_bound() && !user.is_superuser
                && !model.object_allows(user, "update", &current)
            {
                return Err(FexuError::NotFound);
            }
            if !same_bindings(&project(&current), previous) {
                return Err(FexuError::Validation("stale media bindings".into()));
            }
            let body = payload(&current, bound)?;
            let fields = registry.field_slice(model.meta());
            http::reject_locked(fields, &body, false).map_err(FexuError::Validation)?;
            if body.keys().any(|key| {
                !fields.iter().any(|field| {
                    field.name == key && !audit::concealed(field)
                }) || !model.field_contracts().iter().any(|contract| {
                    contract.column == key && contract.in_update
                })
            }) {
                return Err(FexuError::Forbidden);
            }
            let mut updated = model
                .update_in(tx, id, Value::Object(body), &scope, user)
                .await?;
            if !same_bindings(&project(&updated), bound) {
                return Err(FexuError::Validation("incorrect media bindings".into()));
            }
            audit::insert(
                tx,
                &audit::Event {
                    actor_id: user.id,
                    model_key: model_key.to_owned(),
                    record_id: id.to_string(),
                    action: "update".into(),
                    outcome: "ok".into(),
                    summary: audit::change_summary(
                        model.meta(),
                        Some(&current),
                        Some(&updated),
                    ),
                    operation_id: None,
                },
            )
            .await?;
            redact(model.meta(), &mut updated);
            Ok(updated)
        },
    )
    .await
    .map_err(AdminMediaError::Save)
}

fn same_bindings(actual: &[BoundMedia], expected: &[BoundMedia]) -> bool {
    actual.len() == expected.len()
        && expected.iter().all(|field| {
            let mut matches = actual.iter().filter(|item| item.field == field.field);
            matches.next().is_some_and(|item| item.media == field.media) && matches.next().is_none()
        })
        && expected.iter().enumerate().all(|(index, field)| {
            !expected[..index]
                .iter()
                .any(|item| item.field == field.field)
        })
}
