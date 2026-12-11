# Record content translations: Northline pilot

> **Proposed for v0.4.0.** The opt-in Board example implements the storage and fallback pilot. The native admin editor and Northline integration are not implemented. [Record translations #193](https://github.com/Iam-Sanja/fexu-rs/issues/193) · [Framework localization RFC](i18n-architecture.md) · [Roadmap](roadmap.md)

## First user story

An editor opens an existing project in the native admin and translates its title without replacing the original. This is a proposed Fexu feature, not the custom editorial records used by the Northline demo. The following titles are fixture data:

| Content language | Project title | Role |
| --- | --- | --- |
| English (`en`) | Harbor House | Existing source value |
| German (`de`) | Hafenhaus | Translation |
| French (`fr`) | Maison du Port | Translation |

1. Keep the ordinary title field on the project form. Beside it, add a keyboard-accessible **Translations** link to a server-rendered editor for that field. Use a page for the first version so it works without JavaScript; a dialog can later enhance that same flow.
2. Show the English source title and mark German and French as **Missing** or **Translated**. The editor saves or removes one language at a time. A missing German translation previews **Harbor House**, with an English-source label. The preview must not save a copy as a German translation.
3. Save **Hafenhaus**, reload, and confirm the original is still **Harbor House**. On the Northline project detail page the app selects German explicitly and renders **Hafenhaus**; an English request still renders **Harbor House**. Deleting the German translation restores source fallback. This exercise must edit the native translation editor, not a second model's ordinary CRUD form.

## Proposed first-slice decisions

- **Separate UI and content languages.** An app explicitly enables an allowlist of content languages. The pilot uses canonical `en`, `de`, and `fr`. A French record translation does not require or imply a French admin UI catalog; the admin chrome keeps its existing EN/DE behavior. This is a proposed clarification of the broader RFC's shipped-catalog requirement. No translation service or automatic translation is involved.
- **Opt in one field on one UUID-keyed model.** Start with the visible, normally editable project title. The application explicitly declares English as the model's source locale for this pilot. Existing rows keep their values and are not assumed to be English in other projects; mixed-language existing records are out of scope until there is an explicit per-record source migration. Changing the source locale of an enrolled model is not a settings toggle.
- **Preserve the source column.** Prototype a typed companion table for the pilot model, with the parent UUID, locale and translated title. A unique constraint on parent and locale prevents duplicate title translations; a foreign key to the parent with delete cascade prevents orphan translations. The title field is implicit in this pilot table. The eventual generalized field identity and schema are not locked down by this decision. Use an opt-in, additive migration on SQLite and PostgreSQL; do not rewrite previous migrations or add one field per language.
- **Read the translation only after opening the authorized source record.** The app's detail handler opts in with an explicit enabled locale. For the source locale, unsupported locale, or missing translation, return the original title. Do not silently change ordinary model reads, public JSON, search, ordering, relation pickers, or caching behavior. For the pilot, do not cache localized detail output in a shared cache.
- **Protect writes as normal record edits.** Require the same record-update permission and object scope as the ordinary edit, plus CSRF and the source title's validation (including Unicode length). Create/update/remove and the associated audit entry commit together. The edit must reject a stale source title or stale translation revision instead of overwriting newer work; prove the check and write are atomic on both databases. Do not display or audit hidden fields through this feature.

## Work in reviewable PRs

| PR | Deliverable | Gate |
| --- | --- | --- |
| 1. Storage and opt-in contract | One pilot parent model and its title translations; explicit locale allowlist and source declaration; lookup with fallback | SQLite/PostgreSQL integration: existing original without changes, duplicate rejection, source fallback and parent deletion |
| 2. Native admin editor | Accessible, server-rendered title editor with missing status, preview, save and remove | Keyboard/browser flow and integration for ordinary edit permissions, validation, concurrent edits and audit rollback |
| 3. Northline detail preview | Read the translated title through the framework on one demo detail route; document how to opt in and where fallback applies | EN/DE/FR end-to-end screenshot or browser test, including fallback after removal; original title and existing JSON unchanged |

Model/field labels, localized search/ordering, translation import/export, bulk lists and additional field types remain separate. The first release must not claim those features or close #193 just because this pilot works.
