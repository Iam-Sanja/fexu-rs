//! Opt-in storage and lookup for the Northline project-title pilot.
//! Nothing in this module is mounted as a route or registered with the admin.

use fexu::core::{FexuError, QueryScope};
use fexu::db::driver::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use fexu::db::{col, conclude, kind_of, ModelQuery, ModelRepository, Related};
use fexu::prelude::*;
use fexu::serde::{Deserialize, Serialize};
use fexu::FexuChoice;

use crate::project::{install, Project};

/// The pilot model explicitly declares English as the source for every enrolled row.
pub const PROJECT_TITLE_SOURCE_LOCALE: &str = "en";

#[derive(Clone, Copy, Debug, PartialEq, Eq, FexuChoice)]
enum TitleLocale {
    #[choice(value = "de", de = "Deutsch", en = "German")]
    German,
    #[choice(value = "fr", de = "Französisch", en = "French")]
    French,
}

#[derive(Debug, FexuModel, Serialize, Deserialize)]
#[fexu(
    table = "board_project_title_translations",
    unique_together = "project_id, locale"
)]
struct ProjectTitleTranslation {
    #[field(primary_key, auto)]
    id: Uuid,
    #[field(foreign_key = "board_projects.id", on_delete = "cascade")]
    project_id: Uuid,
    #[field(choice)]
    locale: TitleLocale,
    #[field(required, min_length = 1, max_length = 80)]
    title: String,
}

/// Apply the additive pilot schema once, after the existing Board project table.
/// Normal Board bootstrap deliberately does not enable translation storage.
pub async fn apply_project_title_translations(db: &DatabaseConnection) -> Result<(), String> {
    let kind = kind_of(db.get_database_backend()).map_err(|error| error.to_string())?;
    let tx = db.begin().await.map_err(|error| error.to_string())?;
    let result = install::<ProjectTitleTranslation>(&tx, kind).await;
    conclude(tx, result, |error| error.to_string()).await
}

/// The title that the caller may render; the locale describes the text returned,
/// not the requested locale or the language of the admin UI.
#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedProjectTitle {
    pub title: String,
    pub locale: &'static str,
}

/// Resolve a title inside the caller's already-authorized parent scope.
/// An excluded or absent project returns `None`. Unknown, missing and source
/// locales return the English source title. Other database errors are propagated.
pub async fn resolve_project_title(
    db: &DatabaseConnection,
    project_id: Uuid,
    scope: &QueryScope,
    requested_locale: &str,
) -> Result<Option<ResolvedProjectTitle>, FexuError> {
    let Some(project) = Project::get_scoped(db, project_id, scope).await? else {
        return Ok(None);
    };
    let target = match requested_locale {
        "de" => Some("de"),
        "fr" => Some("fr"),
        _ => None,
    };
    if let Some(locale) = target {
        let translations = ProjectTitleTranslation::query()
            .filter(col("project_id").eq(project.id))
            .filter(col("locale").eq(locale))
            .where_related("project_id", Related::<Project>::new().scope(scope.clone()))
            .limit(1)
            .all(db)
            .await?;
        if let Some(translation) = translations.into_iter().next() {
            return Ok(Some(ResolvedProjectTitle {
                title: translation.title,
                locale,
            }));
        }
    }
    Ok(Some(ResolvedProjectTitle {
        title: project.title,
        locale: PROJECT_TITLE_SOURCE_LOCALE,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create_tables, project::ProjectCreate};
    use fexu::core::ScopeValue;
    use fexu::db::DeleteOutcome;

    async fn store_fixture(
        db: &DatabaseConnection,
        project_id: Uuid,
        locale: TitleLocale,
        title: &str,
    ) -> Result<ProjectTitleTranslation, FexuError> {
        ProjectTitleTranslation::create(
            db,
            ProjectTitleTranslationCreate {
                project_id,
                locale,
                title: title.to_owned(),
            },
        )
        .await
    }

    async fn exercise(db: &DatabaseConnection) {
        create_tables(db)
            .await
            .expect("existing Board model tables");
        let owner_id = Uuid::new_v4();
        let other_id = Uuid::new_v4();
        let project = Project::create(
            db,
            ProjectCreate {
                title: "Harbor House".to_owned(),
                owner_id,
                lead_id: None,
                desk_id: None,
            },
        )
        .await
        .expect("project created before pilot migration");
        let scope = QueryScope::Equals {
            column: "owner_id",
            value: ScopeValue::Uuid(owner_id),
        };
        let other_scope = QueryScope::Equals {
            column: "owner_id",
            value: ScopeValue::Uuid(other_id),
        };

        // English and unsupported locales do not query pilot storage.
        let original = ResolvedProjectTitle {
            title: "Harbor House".to_owned(),
            locale: "en",
        };
        for requested in ["en", "es", "de-DE"] {
            assert_eq!(
                resolve_project_title(db, project.id, &scope, requested)
                    .await
                    .expect("source title before opt-in"),
                Some(ResolvedProjectTitle {
                    title: original.title.clone(),
                    locale: original.locale
                })
            );
        }
        apply_project_title_translations(db)
            .await
            .expect("additive migration");
        assert_eq!(
            resolve_project_title(db, project.id, &scope, "de")
                .await
                .expect("missing translation falls back"),
            Some(original)
        );

        let oversized = "é".repeat(81);
        assert!(matches!(
            store_fixture(db, project.id, TitleLocale::French, &oversized).await,
            Err(FexuError::Validation(_))
        ));
        let german = store_fixture(db, project.id, TitleLocale::German, "Hafenhaus")
            .await
            .expect("German title");
        store_fixture(db, project.id, TitleLocale::French, "Maison du Port")
            .await
            .expect("French title");
        let duplicate = store_fixture(db, project.id, TitleLocale::German, "Duplicate").await;
        assert!(
            duplicate.is_err(),
            "database must reject a duplicate title locale"
        );
        let orphan = store_fixture(db, Uuid::new_v4(), TitleLocale::French, "Orphan").await;
        assert!(
            orphan.is_err(),
            "database must reject an orphan translation"
        );
        for (locale, title) in [
            ("en", "Harbor House"),
            ("de", "Hafenhaus"),
            ("fr", "Maison du Port"),
        ] {
            assert_eq!(
                resolve_project_title(db, project.id, &scope, locale)
                    .await
                    .expect("authorized lookup"),
                Some(ResolvedProjectTitle {
                    title: title.to_owned(),
                    locale
                })
            );
        }
        assert_eq!(
            resolve_project_title(db, project.id, &other_scope, "de")
                .await
                .expect("excluded rows are absent"),
            None
        );
        assert_eq!(
            resolve_project_title(db, Uuid::new_v4(), &scope, "de")
                .await
                .expect("missing record is absent"),
            None
        );
        assert_eq!(
            Project::get_scoped(db, project.id, &scope)
                .await
                .unwrap()
                .unwrap()
                .title,
            "Harbor House"
        );

        assert!(matches!(
            ProjectTitleTranslation::delete(db, german.id)
                .await
                .unwrap(),
            DeleteOutcome::Deleted
        ));
        let fallback = resolve_project_title(db, project.id, &scope, "de")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (fallback.title.as_str(), fallback.locale),
            ("Harbor House", "en")
        );
        assert!(matches!(
            Project::delete_scoped(db, project.id, &scope)
                .await
                .unwrap(),
            DeleteOutcome::Deleted
        ));
        let remaining = ProjectTitleTranslation::query()
            .filter(col("project_id").eq(project.id))
            .all(db)
            .await
            .unwrap();
        assert!(remaining.is_empty(), "parent deletion must cascade");
    }

    #[tokio::test]
    async fn sqlite_project_title_translation_storage_and_fallback() {
        let db = fexu::db::connect("sqlite::memory:").await.expect("sqlite");
        exercise(&db).await;
    }

    #[tokio::test]
    #[ignore = "requires DATABASE_URL, CREATEDB, and an approved PostgreSQL test database"]
    async fn postgres_project_title_translation_storage_and_fallback() {
        let admin = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let disposable = fexu::db::DisposablePostgres::create(&admin)
            .await
            .expect("isolated postgres");
        let db = fexu::db::connect(disposable.url()).await.expect("postgres");
        exercise(&db).await;
        db.close().await.expect("close");
        disposable.drop_database().await.expect("drop");
    }
}
