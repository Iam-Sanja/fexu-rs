# Security policy

## Reporting a vulnerability

Use GitHub’s [private vulnerability report form](https://github.com/Iam-Sanja/fexu-rs/security/advisories/new), or select **Report a vulnerability** on the repository’s [Security page](https://github.com/Iam-Sanja/fexu-rs/security). A GitHub sign-in is required. Do not post vulnerability details in public issues, discussions, or pull requests. If the private form is unavailable, ask for a private reporting channel without sharing any details publicly.

Include the affected crate or component, exact version or commit, relevant configuration, and observed impact. Use disposable data when documenting what you observed, and remove secrets, tokens, and personal data from logs and attachments. Coordinate disclosure through the private report. There is no bug bounty or guaranteed response time.

## Versions and maintenance

The latest published release is [Fexu 0.2.0](https://github.com/Iam-Sanja/fexu-rs/releases/tag/v0.2.0). `main` contains unreleased work toward 0.3.0; fixes on `main` are not automatically available on crates.io. Fexu remains experimental. Security fixes are best effort; older releases have no guaranteed backport or support window. See the [version guide](https://github.com/Iam-Sanja/fexu-rs/blob/main/manual/versions.md) for current release status.

## Security boundaries

Fexu’s [threat model](https://github.com/Iam-Sanja/fexu-rs/blob/main/docs/security.md), [authentication and admin guide](https://github.com/Iam-Sanja/fexu-rs/blob/main/manual/topics/auth-and-admin.md), and [deployment guide](https://github.com/Iam-Sanja/fexu-rs/blob/main/manual/how-to/deployment.md) describe what the framework checks and what the application operator must configure. Anonymous model access is an explicit grant, custom routes need their own authorization, and the sample PostgreSQL credentials are for local development only. A passing [dependency audit](https://github.com/Iam-Sanja/fexu-rs/actions/workflows/security.yml) is not production certification.
