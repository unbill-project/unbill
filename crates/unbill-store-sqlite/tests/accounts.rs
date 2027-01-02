use argon2::{Argon2, PasswordHash, PasswordVerifier};
use diesel::{connection::SimpleConnection, prelude::*};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use unbill_model::{Currency, LedgerDoc, LedgerId, Timestamp};
use unbill_storage::LedgerStore;
use unbill_store_memory::InMemoryStore;
use unbill_store_sqlite::SqliteStore;

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

fn connection(root: &std::path::Path) -> SqliteConnection {
    SqliteConnection::establish(root.join("unbill.sqlite3").to_str().unwrap()).unwrap()
}

fn downgrade(root: &std::path::Path, first_removed: &str) {
    let mut conn = connection(root);
    let first_removed = diesel::migration::MigrationVersion::from(first_removed);
    while conn
        .applied_migrations()
        .unwrap()
        .iter()
        .any(|version| version >= &first_removed)
    {
        conn.revert_last_migration(MIGRATIONS).unwrap();
    }
}

#[tokio::test]
async fn fresh_database_never_seeds_admin() {
    let root = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert!(store.list_accounts().await.unwrap().is_empty());
    drop(store);
    let reopened = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert!(reopened.list_accounts().await.unwrap().is_empty());
}

#[tokio::test]
async fn account_upgrade_marks_only_existing_admin_and_preserves_account_data() {
    let root = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    for name in ["admin", "alice", "Admin"] {
        store
            .create_account(name, &format!("{name} hash"))
            .await
            .unwrap();
        store
            .create_session(&format!("{name} session"), name)
            .await
            .unwrap();
    }
    let id = LedgerId::new();
    let mut doc = LedgerDoc::new(
        id,
        "Existing".into(),
        Currency::from_code("USD").unwrap(),
        Timestamp::from_millis(1),
    )
    .unwrap();
    store.save_ledger(&id.to_string(), &mut doc).await.unwrap();
    store.grant_ledger("admin", id).await.unwrap();
    let document_hash = doc.state_hash();
    drop(store);
    downgrade(root.path(), "00000000000005");

    let upgraded = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    for name in ["admin", "alice", "Admin"] {
        let account = upgraded.get_account(name).await.unwrap().unwrap();
        assert_eq!(account.name, name);
        assert_eq!(account.password_hash, format!("{name} hash"));
        assert_eq!(account.is_admin, name == "admin");
        assert_eq!(
            upgraded
                .resolve_session(&format!("{name} session"))
                .await
                .unwrap(),
            Some(name.to_owned())
        );
    }
    assert!(upgraded.account_has_ledger("admin", id).await.unwrap());
    assert!(!upgraded.account_has_ledger("alice", id).await.unwrap());
    assert_eq!(
        upgraded
            .load_ledger(&id.to_string())
            .await
            .unwrap()
            .unwrap()
            .state_hash(),
        document_hash
    );

    // Stored flags, rather than names, survive password changes and later opens.
    connection(root.path())
        .batch_execute("UPDATE accounts SET is_admin = (name = 'alice');")
        .unwrap();
    upgraded
        .set_account_password("admin", "new admin hash")
        .await
        .unwrap();
    upgraded
        .set_account_password("alice", "new alice hash")
        .await
        .unwrap();
    drop(upgraded);
    let reopened = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert!(
        !reopened
            .get_account("admin")
            .await
            .unwrap()
            .unwrap()
            .is_admin
    );
    assert!(
        reopened
            .get_account("alice")
            .await
            .unwrap()
            .unwrap()
            .is_admin
    );
}

#[tokio::test]
async fn legacy_upgrade_seeds_admin_with_all_existing_ledgers() {
    let root = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    let id = LedgerId::new();
    let mut doc = LedgerDoc::new(
        id,
        "Existing".into(),
        Currency::from_code("USD").unwrap(),
        Timestamp::now().unwrap(),
    )
    .unwrap();
    store.save_ledger(&id.to_string(), &mut doc).await.unwrap();
    drop(store);

    downgrade(root.path(), "00000000000004");

    let upgraded = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert_eq!(upgraded.list_accounts().await.unwrap(), vec!["admin"]);
    assert!(upgraded.account_has_ledger("admin", id).await.unwrap());
    let account = upgraded.get_account("admin").await.unwrap().unwrap();
    assert!(account.is_admin);
    let hash = PasswordHash::new(&account.password_hash).unwrap();
    Argon2::default().verify_password(b"admin", &hash).unwrap();
    drop(upgraded);
    let reopened = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert_eq!(
        reopened.get_account("admin").await.unwrap().unwrap(),
        account
    );
    assert!(reopened.account_has_ledger("admin", id).await.unwrap());
}

#[tokio::test]
async fn new_accounts_are_ordinary_in_both_backends_even_when_named_admin() {
    let root = tempfile::tempdir().unwrap();
    let sqlite = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    let memory = InMemoryStore::default();
    for store in [&sqlite as &dyn LedgerStore, &memory] {
        for name in ["alice", "admin"] {
            store.create_account(name, "initial hash").await.unwrap();
            assert!(!store.get_account(name).await.unwrap().unwrap().is_admin);
            store
                .set_account_password(name, "updated hash")
                .await
                .unwrap();
            let account = store.get_account(name).await.unwrap().unwrap();
            assert_eq!(account.password_hash, "updated hash");
            assert!(!account.is_admin);
        }
    }
    drop(sqlite);
    let reopened = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert!(
        !reopened
            .get_account("admin")
            .await
            .unwrap()
            .unwrap()
            .is_admin
    );
}

#[tokio::test]
async fn account_upgrade_without_admin_does_not_create_or_promote_accounts() {
    let root = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    store
        .create_account("alice", "existing hash")
        .await
        .unwrap();
    drop(store);
    downgrade(root.path(), "00000000000005");

    let upgraded = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    assert_eq!(upgraded.list_accounts().await.unwrap(), vec!["alice"]);
    assert!(
        !upgraded
            .get_account("alice")
            .await
            .unwrap()
            .unwrap()
            .is_admin
    );
}

#[tokio::test]
async fn failed_admin_backfill_rolls_back_column_and_migration_record() {
    let root = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    store
        .create_account("admin", "existing hash")
        .await
        .unwrap();
    store
        .create_session("existing session", "admin")
        .await
        .unwrap();
    drop(store);
    downgrade(root.path(), "00000000000005");

    let mut conn = connection(root.path());
    conn.batch_execute(
        "CREATE TRIGGER reject_admin_backfill BEFORE UPDATE ON accounts
         BEGIN SELECT RAISE(ABORT, 'backfill failed'); END;",
    )
    .unwrap();
    assert!(SqliteStore::open(root.path().to_path_buf()).await.is_err());
    let has_column = diesel::select(diesel::dsl::sql::<diesel::sql_types::Bool>(
        "EXISTS(SELECT 1 FROM pragma_table_info('accounts') WHERE name = 'is_admin')",
    ))
    .get_result::<bool>(&mut conn)
    .unwrap();
    assert!(!has_column);
    assert!(
        !conn
            .applied_migrations()
            .unwrap()
            .contains(&"00000000000005".into())
    );
    conn.batch_execute("DROP TRIGGER reject_admin_backfill;")
        .unwrap();
    drop(conn);

    let upgraded = SqliteStore::open(root.path().to_path_buf()).await.unwrap();
    let account = upgraded.get_account("admin").await.unwrap().unwrap();
    assert!(account.is_admin);
    assert_eq!(account.password_hash, "existing hash");
    assert_eq!(
        upgraded.resolve_session("existing session").await.unwrap(),
        Some("admin".into())
    );
}
