# Localization in the admin

[Overview](index.md) · Architecture: [i18n.md](i18n.md)

## Formats

The HTML admin formats numbers in `display_cell`: German uses periods for digit grouping, English uses commas. Fields ending in `_cents` use the project currency and two decimal places; stored values remain integer cents. Date values retain their database representation. The server does not call `Intl`.

## Language of the native admin

The saved `fexu_locale` cookie takes precedence. Without it, the admin selects the highest weighted supported primary language in `Accept-Language` (`en` or `de`). Region tags match their base language, zero-quality entries are ignored, and equal quality preserves header order. Without a supported preference the admin uses the configured default and fallback, then English. This correction applies to development source toward v0.3.0; it does not add a new locale.

Widget configuration diagnostics from `AdminRegistry::widget` and `AdminRegistry::seal` are developer-facing and use English independently of the selected admin locale. See [custom admin widgets](admin-custom-widgets.md) for the diagnostic codes.

## Language of the project pages and application views

`negotiate_locale` in `crates/fexu-api/src/pages.rs` checks in this order:

1. `?lang=` only if the value is `de` or `en`, optionally with region such as `de-DE`.
2. The supported browser language with the highest positive `q` weight across all `Accept-Language` fields. Regional variants match their base language; ties preserve header order. Unsupported tags and zero, malformed or out-of-range weights are ignored.
3. `project.default_locale`.
4. `project.fallback_locale`, otherwise `en`.

The selected language is added to the Tera context as `locale`; it never becomes a file path. Tera escapes rendered text. Generated projects link to `/?lang=de` and `/?lang=en`.

In unreleased development source toward v0.3.0, built-in HTML CRUD views (including forms and their validation messages) and HTML errors from `fexu::views` use the same browser ranking, but keep their German fallback if no preference matches. They do not consume `?lang=` or the project locale settings. This does not change the admin cookie, JSON responses or application-owned text.

## Experimental record-content pilot

The Board example implements the storage leg of the [Northline design draft](https://github.com/Iam-Sanja/fexu-rs/pull/362) for [#193](https://github.com/Iam-Sanja/fexu-rs/issues/193). It explicitly declares English source content, with canonical German and French translation targets independent of UI catalogs. The additive companion table enforces one title per project and locale and cascades parent deletion. Its installation is explicit and transactional; it is not run by the normal Board bootstrap.

`board::resolve_project_title` takes the caller's authorized project scope; it returns no result for an absent or excluded project. It returns the actual locale of the chosen text, using English for source or fallback. Only exact `de` and `fr` request codes select a translation in this pilot. It does not negotiate browser languages or alter normal model reads. Do not mount this helper as a public route without the app's normal authorization. The sample does not expose a translation write endpoint, audit flow or editing UI.

## CLI

`FEXU_LOCALE=en` or `de` selects the CLI catalog. When `FEXU_LOCALE` is unset, `crates/fexu-cli/src/text.rs` uses English and does not inherit the application UI locale. Project-generation, model-generation and development-server start/stop messages come from that catalog. The generated `fexu dev` program emits the English startup line `Fexu listening at http://...`. `fexu migrate make` prints `No schema changes. No migration was written.` when the schema is unchanged. `fexu migrate status` prints English headings such as `Auth migrations` unless the locale is `de`, in which case the heading is `Auth-Migrationen`. The stored states stay `angewendet` and `ausstehend`. A locale other than `de` displays those states as `applied` and `pending`. The sentences `Angewendet` and `Keine Schemaänderung` are not in the source tree.

## Tests

`examples/myshop/tests/admin_html.rs` checks the login page for English and German headers, quality ranking and exclusions, and for saved-locale precedence. Tests in `crates/fexu-api/src/pages.rs` check English fallback and invalid locales. The admin registry tests reject invalid branding colors.
