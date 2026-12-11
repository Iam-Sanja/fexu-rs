# Fexu documentation

**Build database-backed Rust web applications with models, migrations, server-rendered pages, an admin, authentication, jobs and an integrated CLI.**

This manual documents **Fexu 0.2.0**, the latest published release, and may include explicitly labelled development updates toward **0.3.0** after they merge. Fexu remains experimental and is not declared production-ready. The GitHub Pages site reflects the current manual on `main`; the immutable 0.2.0 snapshot is in the [release tag](https://github.com/Iam-Sanja/fexu-rs/tree/v0.2.0/manual).

The dependency modernization for 0.3.0 is merged into development source, not published. For exact installed APIs consult the release snapshot; see [documentation versions](versions.md).

## Start here

1. [Installation](getting-started/installation.md) — install Rust and the CLI.
2. [Quickstart](getting-started/quickstart.md) — generate and start a project.
3. [Your first app: Bookstore](tutorial/first-project.md) — complete files for models, settings, views, URLs, templates and admin.
4. [CLI reference](reference/cli.md) — all current CLI commands and options.

## Learn features

| Topic | Guide |
| --- | --- |
| Project settings | [Settings and environment](reference/settings.md) |
| Models | [Models and fields](topics/models.md) |
| Database | [SQLite and PostgreSQL](topics/database.md) |
| ORM | [Queries, filters and pagination](topics/orm.md) |
| Schema changes | [Migrations](topics/migrations.md) |
| HTTP | [Views and URL routing](topics/views-and-urls.md) |
| HTML | [Templates](topics/templates.md) |
| Forms | [Forms and validation](topics/forms.md) |
| Accounts | [Authentication and admin](topics/auth-and-admin.md) |
| Jobs | [Background jobs](topics/jobs.md) |
| Hosting | [Docker and deployment](how-to/deployment.md) |

## References and versions

- [Full CLI reference](reference/cli.md)
- [Project configuration reference](reference/settings.md)
- [Documentation versions](versions.md)
- [Upgrade from 0.1.2 to 0.2.0](how-to/upgrade-0.1.2-to-0.2.md)
- [Prepare to upgrade from 0.2.0 to 0.3.0](how-to/upgrade-0.2-to-0.3.md)

This site intentionally excludes internal audits, issue timelines and engineering worklogs. Source history and contributor notes remain in the repository, separate from this user manual.
