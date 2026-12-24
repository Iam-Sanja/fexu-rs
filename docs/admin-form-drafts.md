# Form drafts

[Overview](admin.md) · Security: [admin-security.md](admin-security.md)

## Purpose

The foreign key selection is its own GET page. The draft keeps the remaining, not yet saved fields on the server, bound to the session. The URL contains the draft ID and the selected key, not the form content.

`save=rows` saves a draft without writing a model row. Keys `inline_*`, `extra_*` and `basis` are retained; passwords, CSRF values and keys containing `password` are excluded. Limits are 8 KiB, 30 minutes and 20 drafts per session.

## Storage

The table is `_fexu_admin_drafts`, created by `crates/fexu-auth/migrations/0002_admin_journal.json`.

| Column | Contents |
|---|---|
| `id` |Random UUID|
| `session_id` |Text UUID of the session, foreign key on `_fexu_sessions.id` with `ON DELETE CASCADE`|
| `user_id` |Text UUID of the user|
| `model_key` |Registered model key|
| `record_id` |Empty when created, otherwise the record ID|
| `purpose` |`form` or `bulk`|
| `payload` |JSON, not more than 8192 bytes|
| `expires_at` | 30 minutes after creation |

A session may have at most 20 drafts. Cleanup removes expired drafts first, then the oldest. Every save creates a new ID, so two tabs never overwrite each other.

## What is not stored

Excluded values are password fields, names containing `password`, `token`, `secret` or `csrf`, names ending in `_hash` or `_secret`, the CSRF field, `next`, `save` and unknown keys. Reading a draft checks session, user, model, purpose and flow. Another user cannot read it.

## Workflow

1. `POST /admin/models/{model}/draft` or `POST /admin/models/{model}/{id}/draft` stores the allowed fields and responds 303 to the selection page with `?draft=`.
2. The selection links back to `draft` and the selected foreign key.
3. The form sets `_use_draft`, fills missing fields from the draft and gives explicit query selections precedence.
4. A validation error renders the submitted values and keeps the draft ID without setting `_use_draft`.
5. A successful save deletes the draft. Cancel is a GET; the draft remains until expiration.

## Retrying a save

In the development workspace, the final HTML save checks a supplied `_draft` against the session, user, model, form purpose, record and expiry. Create drafts and edit drafts are distinct. A conditional delete must affect exactly one row inside the save transaction. The database rolls the deletion back with the parent, lines and audit entries on failure. Two requests cannot both commit the same draft.

A stale or malformed draft on an otherwise valid submission returns HTTP 409. Inspect the saved data before starting over. A conflict can also mean the draft expired or belongs to a different operation. A new draft starts a separate operation.

For a new model without a draft, the standard form carries a hidden `_create_key`. Rendering the form makes no database write. Validation keeps the key so the user can correct the input. A successful save records the key indirectly in the same transaction as the model and any inline rows. Repeating the create returns HTTP 409 while the audit entry survives. See [create key scope and retention](admin-backend.md#retrying-a-create).

Older clients that omit both fields retain their existing behavior. Opening a fresh form generates a new key. The key does not cover edits, bulk actions or external payments.

The final POST rechecks fields, relations and policies. A draft never grants permission to write.

Code: `crates/fexu-admin/src/drafts.rs`, handler in `html.rs`. Test: `admin_v018_drafts_inlines_bulk_and_audit`.

## Keyboard retry in Chromium

CI runs the [admin relations suite](../tests/browser/admin-relations.spec.js) on SQLite and PostgreSQL 16. The keyboard case uses a 390 × 844 viewport with JavaScript disabled. It submits a short item name, checks focus on the alert, then uses Tab and Enter to follow the error link. Both the shelf selection and create key must survive validation.

Playwright forwards the corrected POST once and checks that the server returned 303. It substitutes 204 for that redirect so Chromium keeps the original form open. Pressing Enter again must return 409. Searching for the generated name must find exactly one item. The 204 is a test simulation. This check covers keyboard navigation and accessible link text. Screen-reader output and physical mobile devices require separate testing.

### Run the PostgreSQL browser check

From the repository root with Rust, Node.js, Docker, curl and OpenSSL installed, run

```bash
(cd tests/browser && npm ci && npx playwright install chromium)
bash scripts/test-admin-browser-postgres.sh
```

The [script](../scripts/test-admin-browser-postgres.sh) reuses a local `postgres:16` image. If it is missing, CI uses the [download helper](../scripts/ci-pull-image.sh) for up to three attempts of 90 seconds each. Machines without `timeout` try one pull. A failed download stops the run. Container startup and test failures are never retried.

The script starts a fresh PostgreSQL container on a random loopback port and the admin fixture on `127.0.0.1:4175`. It supplies its own database URL. Leave that port free. Only the Playwright `admin-relations` project runs in this step. It covers scoped pickers, relations, invalid input, inlines, bulk permissions and the keyboard retry. A final SQL check requires exactly one retry item linked to Regal 01. The script stops the server and removes its container and anonymous volume on exit.

This is local HTTP coverage. A reverse proxy, real screen reader and mobile hardware require separate checks.
