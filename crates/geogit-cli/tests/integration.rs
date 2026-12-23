//! Integration tests for all geogit CLI commands.
//!
//! Tests exercise the binary via `std::process::Command` to verify end-to-end behavior.
//! Each test creates a temporary directory, initializes a repo, and runs CLI commands.

#[path = "integration/feature_merge.rs"]
mod feature_merge;
// windows has no colon in file names, and kart names a crs file EPSG:4326.wkt
#[cfg(not(windows))]
#[path = "integration/kart_repository.rs"]
mod kart_repository;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Run geogit with given args in the given directory.
fn run(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let output = Command::new(env!("CARGO_BIN_EXE_ggt"))
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("failed to run geogit");
    (
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
        output.status.success(),
    )
}

/// Set up git config in a temp dir.
fn setup_git_config(dir: &Path) {
    Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(dir)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test User"])
        .current_dir(dir)
        .output()
        .unwrap();
}

/// Create a temp dir for tests.
fn tempdir(prefix: &str) -> TempDir {
    TempDir::new(prefix)
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "geogit-test-{}-{}-{}",
            prefix,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn gpkg_point_blob(x: f64, y: f64) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&[0x47, 0x50]);
    data.push(0x00);
    data.push(0x01);
    // a GeoPackage carries the table's srs id in every geometry, Kart stores zero instead
    data.extend_from_slice(&4326i32.to_le_bytes());
    data.push(0x01);
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&x.to_le_bytes());
    data.extend_from_slice(&y.to_le_bytes());
    data
}

/// Create a minimal GeoPackage with one table for testing import.
fn create_test_gpkg(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE gpkg_spatial_ref_sys (
            srs_name TEXT NOT NULL,
            srs_id INTEGER NOT NULL PRIMARY KEY,
            organization TEXT NOT NULL,
            organization_coordsys_id INTEGER NOT NULL,
            definition TEXT NOT NULL,
            description TEXT
        );
        INSERT INTO gpkg_spatial_ref_sys VALUES ('WGS 84', 4326, 'EPSG', 4326, 'GEOGCS[\"WGS 84\"]', NULL);
        CREATE TABLE gpkg_contents (
            table_name TEXT NOT NULL PRIMARY KEY,
            data_type TEXT NOT NULL DEFAULT 'features',
            identifier TEXT UNIQUE,
            description TEXT DEFAULT '',
            last_change DATETIME,
            min_x DOUBLE, min_y DOUBLE, max_x DOUBLE, max_y DOUBLE,
            srs_id INTEGER
        );
        CREATE TABLE gpkg_geometry_columns (
            table_name TEXT NOT NULL,
            column_name TEXT NOT NULL,
            geometry_type_name TEXT NOT NULL,
            srs_id INTEGER NOT NULL,
            z TINYINT NOT NULL,
            m TINYINT NOT NULL,
            CONSTRAINT pk_geom PRIMARY KEY (table_name, column_name)
        );
        INSERT INTO gpkg_contents (table_name, data_type, identifier) VALUES ('cities', 'features', 'Cities');
        INSERT INTO gpkg_geometry_columns VALUES ('cities', 'geom', 'POINT', 4326, 0, 0);
        CREATE TABLE cities (
            fid INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            population INTEGER,
            geom BLOB
        );
        ",
    )
    .unwrap();
    let mut stmt = conn
        .prepare("INSERT INTO cities VALUES (?1, ?2, ?3, ?4)")
        .unwrap();
    stmt.execute(rusqlite::params![
        1,
        "Tokyo",
        13960000,
        gpkg_point_blob(139.6917, 35.6895)
    ])
    .unwrap();
    stmt.execute(rusqlite::params![
        2,
        "Delhi",
        11034555,
        gpkg_point_blob(77.2090, 28.6139)
    ])
    .unwrap();
    stmt.execute(rusqlite::params![
        3,
        "Shanghai",
        24870895,
        gpkg_point_blob(121.4737, 31.2304)
    ])
    .unwrap();
}

fn create_test_shapefile(path: &Path) {
    let table = shapefile::dbase::TableWriterBuilder::new()
        .add_character_field(shapefile::dbase::FieldName::try_from("name").unwrap(), 50);
    let mut writer = shapefile::Writer::from_path(path, table).unwrap();
    let mut record = shapefile::dbase::Record::default();
    record.insert(
        "name".to_string(),
        shapefile::dbase::FieldValue::Character(Some("Tokyo".to_string())),
    );
    writer
        .write_shape_and_record(&shapefile::Point::new(139.6917, 35.6895), &record)
        .unwrap();
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[test]
fn test_version() {
    let dir = tempdir("version");
    let (stdout, _, success) = run(dir.path(), &["version"]);
    assert!(success);
    assert!(stdout.contains("geogit"));
}

#[test]
fn test_init() {
    let dir = tempdir("init");
    let target = dir.path().join("repo");
    let (stdout, _, success) = run(dir.path(), &["init", target.to_str().unwrap()]);
    assert!(success, "init failed");
    assert!(stdout.contains("Initialized"));
    assert!(target.join(".git").exists());
}

#[test]
fn test_init_with_spatial_filter() {
    let dir = tempdir("init-sf");
    let target = dir.path().join("repo");
    let (stdout, _, success) = run(
        dir.path(),
        &[
            "init",
            target.to_str().unwrap(),
            "--spatial-filter=-180,-90,180,90",
        ],
    );
    assert!(success, "init failed");
    assert!(stdout.contains("Spatial filter set"));
    assert!(target.join(".git/geogit/spatial-filter.json").exists());
    let content = fs::read_to_string(target.join(".git/geogit/spatial-filter.json")).unwrap();
    assert!(content.contains("-180,-90,180,90"));
}

#[test]
fn test_import_gpkg_and_status() {
    let dir = tempdir("import-gpkg");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Create a test GeoPackage
    let gpkg = dir.path().join("test.gpkg");
    create_test_gpkg(&gpkg);

    // Import
    let source = format!("GPKG:{}", gpkg.display());
    let (stdout, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");
    assert!(stdout.contains("Imported cities"));
    assert!(stdout.contains("3 features"));

    // Verify the dataset tree was created
    assert!(repo.join("cities/.table-dataset/meta/schema.json").exists());
    assert_eq!(feature_paths(&repo, "cities").len(), 3);

    // Status should show no changes (WC == tree)
    let (stdout, _, success) = run(&repo, &["status"]);
    assert!(success);
    assert!(stdout.contains("clean") || stdout.contains("On branch"));
}

#[test]
fn test_import_two_tables_with_the_same_identifier() {
    let dir = tempdir("import-two-tables-same-identifier");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (_, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");
    let (_, stderr, success) = run(&repo, &["import", &source, "--name", "towns"]);
    assert!(success, "second import failed: {stderr}");

    let working_copy = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let contents: Vec<(String, String, i32)> = working_copy
        .prepare("SELECT table_name, identifier, srs_id FROM gpkg_contents ORDER BY table_name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    assert_eq!(
        contents,
        [
            ("cities".to_string(), "Cities".to_string(), 4326),
            ("towns".to_string(), "towns".to_string(), 4326),
        ]
    );
}

#[test]
fn test_hints_name_the_ggt_binary() {
    let dir = tempdir("hints");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let (stdout, _, success) = run(&repo, &["status"]);
    assert!(success);
    assert!(stdout.contains("`ggt checkout`"), "status hint: {stdout}");

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (stdout, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");
    assert!(stdout.contains("`ggt commit -m"), "import hint: {stdout}");
}

fn git(repo: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?} failed: {stderr}");
    output.stdout
}

fn feature_paths(repo: &Path, dataset: &str) -> Vec<String> {
    let feature_dir = format!("{dataset}/.table-dataset/feature");
    String::from_utf8(git(repo, &["ls-files", "--", &feature_dir]))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn stored_feature(repo: &Path, path: &str) -> geogit_encoding::feature::StoredFeature {
    let data = git(repo, &["cat-file", "blob", &format!(":{path}")]);
    geogit_encoding::feature::StoredFeature::from_msgpack(&data).unwrap()
}

fn feature_files_on_disk(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(feature_files_on_disk(&path));
        } else if [".table-dataset", "feature"]
            .iter()
            .all(|name| path.components().any(|part| part.as_os_str() == *name))
        {
            found.push(path);
        }
    }
    found
}

fn stored_geometries(repo: &Path, dataset: &str) -> Vec<Vec<u8>> {
    let mut geometries: Vec<Vec<u8>> = feature_paths(repo, dataset)
        .iter()
        .map(|path| {
            stored_feature(repo, path)
                .values
                .into_iter()
                .find_map(|value| match value {
                    geogit_encoding::value::ColumnValue::Geometry(data) => Some(data),
                    _ => None,
                })
                .expect("geometry was not stored as a msgpack extension")
        })
        .collect();
    geometries.sort();
    geometries
}

#[test]
fn test_import_gpkg_writes_kart_geometry_and_crs() {
    let dir = tempdir("import-kart-encoding");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("test.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (_, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");

    let crs_path = repo.join("cities/.table-dataset/meta/crs/EPSG%3A4326.wkt");
    assert!(crs_path.exists(), "no crs definition written");
    assert_eq!(fs::read_to_string(&crs_path).unwrap(), "GEOGCS[\"WGS 84\"]");

    let feature = stored_feature(&repo, &feature_paths(&repo, "cities")[0]);
    let geometry = feature
        .values
        .iter()
        .find_map(|value| match value {
            geogit_encoding::value::ColumnValue::Geometry(data) => Some(data),
            _ => None,
        })
        .expect("geometry was not stored as a msgpack extension");
    assert_eq!(&geometry[0..2], b"GP");
    assert_eq!(&geometry[4..8], &[0, 0, 0, 0]);
}

#[test]
fn test_checkout_stamps_the_working_copy_srs_id() {
    let dir = tempdir("checkout-srs-id");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("test.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (_, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");

    let working_copy = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let declared_srs_id: i32 = working_copy
        .query_row(
            "SELECT srs_id FROM gpkg_geometry_columns WHERE table_name = 'cities'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut working_copy_geometries: Vec<Vec<u8>> = working_copy
        .prepare("SELECT geom FROM cities")
        .unwrap()
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|geometry| geometry.unwrap())
        .collect();
    working_copy_geometries.sort();

    assert_eq!(declared_srs_id, 4326);
    for geometry in &working_copy_geometries {
        assert_eq!(
            i32::from_le_bytes(geometry[4..8].try_into().unwrap()),
            declared_srs_id
        );
    }

    let stored = stored_geometries(&repo, "cities");
    assert_eq!(stored.len(), working_copy_geometries.len());
    for geometry in &stored {
        assert_eq!(&geometry[4..8], &[0, 0, 0, 0]);
    }

    let tails = |geometries: &[Vec<u8>]| -> Vec<Vec<u8>> {
        let mut tails: Vec<Vec<u8>> = geometries.iter().map(|g| g[8..].to_vec()).collect();
        tails.sort();
        tails
    };
    assert_eq!(
        tails(&stored),
        tails(&working_copy_geometries),
        "only the srs id should differ between the tree and the working copy"
    );
}

#[test]
fn test_commit_and_log() {
    let dir = tempdir("commit-log");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    // Commit
    let (stdout, stderr, success) = run(&repo, &["commit", "-m", "Initial import"]);
    assert!(success, "commit failed: {stderr}");
    assert!(
        stdout.contains("Initial import") || stdout.contains("master"),
        "unexpected commit output: {stdout}"
    );

    // Log
    let (stdout, _, success) = run(&repo, &["log"]);
    assert!(success);
    assert!(stdout.contains("Initial import"));

    // Log --oneline
    let (stdout, _, success) = run(&repo, &["log", "--oneline"]);
    assert!(success);
    assert!(stdout.contains("Initial import"));
    assert!(!stdout.contains("Author:"));
}

#[test]
fn test_commit_with_no_changes_says_nothing_to_commit() {
    let dir = tempdir("commit-nothing");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    let (_, stderr, success) = run(&repo, &["commit", "-m", "Import"]);
    assert!(success, "commit failed: {stderr}");

    let (stdout, stderr, _) = run(&repo, &["commit", "-m", "Again"]);
    assert!(
        stdout.contains("nothing to commit") || stderr.contains("nothing to commit"),
        "second commit output: {stdout} {stderr}"
    );
}

#[test]
fn test_show() {
    let dir = tempdir("show");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "First commit"]);

    let (stdout, _, success) = run(&repo, &["show", "HEAD"]);
    assert!(success);
    assert!(stdout.contains("First commit"));
}

#[test]
fn test_branch_create_and_switch() {
    let dir = tempdir("branch");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    // Create branch
    let (stdout, _, success) = run(&repo, &["branch", "feature-x"]);
    assert!(success);
    assert!(stdout.contains("Created branch feature-x"));

    // List branches
    let (stdout, _, success) = run(&repo, &["branch"]);
    assert!(success);
    assert!(stdout.contains("feature-x"));
    assert!(stdout.contains("master") || stdout.contains("main"));

    // Switch
    let (stdout, _, success) = run(&repo, &["switch", "feature-x"]);
    assert!(success);
    assert!(stdout.contains("Switched to branch 'feature-x'"));

    // Delete (switch back first)
    run(&repo, &["switch", "master"]);
    let (stdout, _, success) = run(&repo, &["branch", "feature-x", "-d"]);
    assert!(success);
    assert!(stdout.contains("Deleted branch feature-x"));
}

#[test]
fn test_switch_create() {
    let dir = tempdir("switch-create");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    let (stdout, _, success) = run(&repo, &["switch", "-c", "new-branch"]);
    assert!(success);
    assert!(stdout.contains("Switched to branch 'new-branch'"));
}

#[test]
fn test_diff_stat() {
    let dir = tempdir("diff-stat");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "First"]);

    // Add another file and commit
    fs::write(repo.join("extra.txt"), "hello").unwrap();
    Command::new("git")
        .args(["add", "extra.txt"])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "second"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // Diff between commits
    let (stdout, _, success) = run(&repo, &["diff", "HEAD~1", "HEAD"]);
    assert!(success);
    assert!(stdout.contains("extra.txt") || stdout.contains("No differences"));
}

#[test]
fn test_data_ls_info_schema() {
    let dir = tempdir("data");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    // data ls
    let (stdout, _, success) = run(&repo, &["data", "ls"]);
    assert!(success);
    assert!(stdout.contains("cities"));

    // data info
    let (stdout, _, success) = run(&repo, &["data", "info", "cities"]);
    assert!(success);
    assert!(stdout.contains("Dataset: cities"));
    assert!(stdout.contains("Features: 3"));
    assert!(stdout.contains("Columns:"));

    // data schema
    let (stdout, _, success) = run(&repo, &["data", "schema", "cities"]);
    assert!(success);
    assert!(stdout.contains("fid"));
    assert!(stdout.contains("name"));
    assert!(stdout.contains("population"));
    assert!(stdout.contains("geom"));
    assert!(stdout.contains("PK"));
}

#[test]
fn test_export_csv() {
    let dir = tempdir("export-csv");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    let csv_path = dir.path().join("output.csv");
    let (stdout, stderr, success) = run(&repo, &["export", "cities", csv_path.to_str().unwrap()]);
    assert!(success, "export failed: {stderr}");
    assert!(stdout.contains("Exported cities"));

    let csv_content = fs::read_to_string(&csv_path).unwrap();
    assert!(csv_content.contains("fid"));
    assert!(csv_content.contains("name"));
    assert!(csv_content.contains("Tokyo"));
    assert!(csv_content.contains("Delhi"));
    assert!(csv_content.contains("Shanghai"));
}

#[test]
fn test_export_geojson() {
    let dir = tempdir("export-geojson");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    let json_path = dir.path().join("output.geojson");
    let (stdout, stderr, success) = run(&repo, &["export", "cities", json_path.to_str().unwrap()]);
    assert!(success, "export failed: {stderr}");
    assert!(stdout.contains("Exported cities"));

    let content = fs::read_to_string(&json_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!(parsed["type"], "FeatureCollection");
    let features = parsed["features"].as_array().unwrap();
    assert_eq!(features.len(), 3);
    let tokyo = features
        .iter()
        .find(|f| f["properties"]["name"] == "Tokyo")
        .expect("Tokyo feature");
    assert_eq!(tokyo["geometry"]["type"], "Point");
    let coords = tokyo["geometry"]["coordinates"].as_array().unwrap();
    assert!((coords[0].as_f64().unwrap() - 139.6917).abs() < 1e-6);
    assert!((coords[1].as_f64().unwrap() - 35.6895).abs() < 1e-6);
    assert!(!content.contains("\"geometry\": null"));
}

#[test]
fn test_export_gpkg() {
    let dir = tempdir("export-gpkg");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    let out_gpkg = dir.path().join("output.gpkg");
    let (stdout, stderr, success) = run(&repo, &["export", "cities", out_gpkg.to_str().unwrap()]);
    assert!(success, "export gpkg failed: {stderr}");
    assert!(stdout.contains("Exported cities"));
    assert!(out_gpkg.exists());

    // Verify we can read back
    let conn = rusqlite::Connection::open(&out_gpkg).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cities", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
fn test_export_from_a_ref_keeps_the_crs() {
    let dir = tempdir("export-ref-crs");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Import"]);

    let crs_definition = |exported: &Path| -> String {
        rusqlite::Connection::open(exported)
            .unwrap()
            .query_row(
                "SELECT definition FROM gpkg_spatial_ref_sys WHERE srs_id = 4326",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };

    let from_working_tree = dir.path().join("working-tree.gpkg");
    let (_, stderr, success) = run(
        &repo,
        &["export", "cities", from_working_tree.to_str().unwrap()],
    );
    assert!(success, "export failed: {stderr}");
    let from_ref = dir.path().join("from-ref.gpkg");
    let (_, stderr, success) = run(
        &repo,
        &[
            "export",
            "cities",
            from_ref.to_str().unwrap(),
            "--ref",
            "HEAD",
        ],
    );
    assert!(success, "export --ref failed: {stderr}");

    assert_eq!(crs_definition(&from_working_tree), "GEOGCS[\"WGS 84\"]");
    assert_eq!(crs_definition(&from_ref), "GEOGCS[\"WGS 84\"]");
}

#[test]
fn test_export_from_a_ref_leaves_the_working_tree_alone() {
    let dir = tempdir("export-ref-working-tree");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    let description_path = repo.join("cities/.table-dataset/meta/description");
    fs::write(&description_path, "World cities").unwrap();
    run(&repo, &["commit", "-m", "Import"]);

    fs::write(&description_path, "Uncommitted description").unwrap();
    let removed_feature = feature_paths(&repo, "cities").remove(0);
    git(&repo, &["update-index", "--force-remove", &removed_feature]);

    let exported = dir.path().join("from-ref.gpkg");
    let (_, stderr, success) = run(
        &repo,
        &[
            "export",
            "cities",
            exported.to_str().unwrap(),
            "--ref",
            "HEAD",
        ],
    );
    assert!(success, "export --ref failed: {stderr}");

    assert_eq!(
        fs::read_to_string(&description_path).unwrap(),
        "Uncommitted description"
    );
    assert!(
        !feature_paths(&repo, "cities").contains(&removed_feature),
        "export --ref restored a removed feature"
    );

    let exported = rusqlite::Connection::open(&exported).unwrap();
    let feature_count: i64 = exported
        .query_row("SELECT count(*) FROM cities", [], |row| row.get(0))
        .unwrap();
    let description: String = exported
        .query_row(
            "SELECT description FROM gpkg_contents WHERE table_name = 'cities'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(feature_count, 3);
    assert_eq!(description, "World cities");
}

#[test]
fn test_export_from_a_ref_returns_every_feature() {
    let dir = tempdir("export-ref-every-feature");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Import"]);

    let from_working_tree = dir.path().join("working-tree.csv");
    let (_, stderr, success) = run(
        &repo,
        &["export", "cities", from_working_tree.to_str().unwrap()],
    );
    assert!(success, "export failed: {stderr}");
    let from_ref = dir.path().join("from-ref.csv");
    let (_, stderr, success) = run(
        &repo,
        &[
            "export",
            "cities",
            from_ref.to_str().unwrap(),
            "--ref",
            "HEAD",
        ],
    );
    assert!(success, "export --ref failed: {stderr}");

    let sorted_lines = |path: &Path| -> Vec<String> {
        let mut lines: Vec<String> = fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        lines.sort();
        lines
    };
    let ref_lines = sorted_lines(&from_ref);
    assert_eq!(
        ref_lines.len(),
        4,
        "header plus three features: {ref_lines:?}"
    );
    assert_eq!(ref_lines, sorted_lines(&from_working_tree));
}

#[test]
fn test_export_csv_keeps_long_text_with_commas() {
    let dir = tempdir("export-csv-long-text");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let long_name = "Tokyo, the capital of Japan, home to more than thirteen million people";
    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    rusqlite::Connection::open(&gpkg)
        .unwrap()
        .execute("UPDATE cities SET name = ?1 WHERE fid = 1", [long_name])
        .unwrap();
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    let csv_path = dir.path().join("output.csv");
    let (_, stderr, success) = run(&repo, &["export", "cities", csv_path.to_str().unwrap()]);
    assert!(success, "export failed: {stderr}");

    let csv_content = fs::read_to_string(&csv_path).unwrap();
    let tokyo_row = csv_content
        .lines()
        .find(|line| line.starts_with("1,"))
        .expect("Tokyo row");
    assert!(
        tokyo_row.starts_with(&format!("1,\"{long_name}\",13960000,")),
        "unexpected row: {tokyo_row}"
    );
}

// a .prj with no AUTHORITY, so the identifier and the srs id both come from the CRS name
const PROJECTION_WITHOUT_AUTHORITY: &str = concat!(
    "PROJCS[\"NZGD2000 / New Zealand Transverse Mercator 2000\",",
    "GEOGCS[\"NZGD2000\",DATUM[\"New_Zealand_Geodetic_Datum_2000\",",
    "SPHEROID[\"GRS 1980\",6378137,298.257222101]],PRIMEM[\"Greenwich\",0],",
    "UNIT[\"degree\",0.0174532925199433]],PROJECTION[\"Transverse_Mercator\"],UNIT[\"metre\",1]]"
);

#[test]
fn test_import_shapefile_with_a_custom_crs() {
    let dir = tempdir("import-shp-custom-crs");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let shp = dir.path().join("places.shp");
    create_test_shapefile(&shp);
    fs::write(shp.with_extension("prj"), PROJECTION_WITHOUT_AUTHORITY).unwrap();
    let source = format!("SHP:{}", shp.display());
    let (_, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "shapefile import failed: {stderr}");

    let identifier = "NZGD2000 _ New Zealand Transverse Mercator 2000";
    let crs_path = repo.join(format!("places/.table-dataset/meta/crs/{identifier}.wkt"));
    assert_eq!(
        fs::read_to_string(&crs_path).unwrap(),
        PROJECTION_WITHOUT_AUTHORITY
    );

    // kart's uint32hash of the crs name, inside its 200000 to 209199 custom range
    let custom_srs_id = 205617;
    let working_copy = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let declared_srs_id: i32 = working_copy
        .query_row(
            "SELECT srs_id FROM gpkg_geometry_columns WHERE table_name = 'places'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(declared_srs_id, custom_srs_id);

    let (srs_name, organization, definition): (String, String, String) = working_copy
        .query_row(
            "SELECT srs_name, organization, definition FROM gpkg_spatial_ref_sys WHERE srs_id = ?1",
            [custom_srs_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(srs_name, "NZGD2000 / New Zealand Transverse Mercator 2000");
    assert_eq!(organization, "NONE");
    assert_eq!(definition, PROJECTION_WITHOUT_AUTHORITY);

    let working_copy_geometry: Vec<u8> = working_copy
        .query_row("SELECT geom FROM places WHERE fid = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        i32::from_le_bytes(working_copy_geometry[4..8].try_into().unwrap()),
        custom_srs_id
    );

    for geometry in stored_geometries(&repo, "places") {
        assert_eq!(&geometry[4..8], &[0, 0, 0, 0]);
    }
}

#[test]
fn test_import_shapefile_stores_real_geometry() {
    let dir = tempdir("import-shp");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let shp = dir.path().join("places.shp");
    create_test_shapefile(&shp);
    let source = format!("SHP:{}", shp.display());
    let (stdout, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "shapefile import failed: {stderr}");
    assert!(stdout.contains("Imported places"));

    let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let geom: Vec<u8> = wc
        .query_row("SELECT geom FROM places WHERE fid = 1", [], |r| r.get(0))
        .unwrap();
    assert_ne!(geom, b"GEOMETRY");
    assert!(
        geom.len() > 8,
        "geometry blob too small: {} bytes",
        geom.len()
    );

    let json_path = dir.path().join("places.geojson");
    let (_, stderr, success) = run(&repo, &["export", "places", json_path.to_str().unwrap()]);
    assert!(success, "export after shapefile import failed: {stderr}");
    let content = fs::read_to_string(&json_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
    let feature = &parsed["features"][0];
    assert_eq!(feature["geometry"]["type"], "Point");
    let coords = feature["geometry"]["coordinates"].as_array().unwrap();
    assert!((coords[0].as_f64().unwrap() - 139.6917).abs() < 1e-6);
    assert!((coords[1].as_f64().unwrap() - 35.6895).abs() < 1e-6);
}

#[test]
fn test_export_list_formats() {
    let dir = tempdir("export-list");
    let (stdout, _, success) = run(dir.path(), &["export", "--list-formats"]);
    assert!(success);
    assert!(stdout.contains("GPKG"));
    assert!(stdout.contains("CSV"));
    assert!(stdout.contains("GEOJSON"));
    assert!(!stdout.contains("SHP"), "SHP is not exportable: {stdout}");
}

#[test]
fn test_export_shapefile_is_rejected() {
    let dir = tempdir("export-shp");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);

    let out_shp = dir.path().join("cities.shp");
    let (_, _, success) = run(&repo, &["export", "cities", out_shp.to_str().unwrap()]);
    assert!(!success, "shapefile export should fail");
    assert!(!out_shp.exists());
    assert!(
        !dir.path().join("cities.geojson").exists(),
        "shapefile export must not write geojson instead"
    );
}

#[test]
fn test_selective_commit() {
    let dir = tempdir("selective-commit");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Import all"]);

    // Now add another dataset manually
    fs::create_dir_all(repo.join("parks/.table-dataset/meta")).unwrap();
    fs::write(
        repo.join("parks/.table-dataset/meta/schema.json"),
        r#"[{"id":"00000000-0000-0000-0000-000000000001","name":"id","dataType":"integer","primaryKeyIndex":0}]"#,
    )
    .unwrap();
    fs::write(repo.join("parks/.table-dataset/meta/title"), "Parks").unwrap();
    fs::write(repo.join("parks/.table-dataset/meta/description"), "").unwrap();

    // Selective commit with only specific dataset
    let (stdout, stderr, success) = run(&repo, &["commit", "-m", "Add parks", "parks"]);
    // Should succeed (commits everything staged - the filter applies to WC sync)
    assert!(
        success || stderr.contains("nothing to commit"),
        "selective commit output: {stdout} {stderr}"
    );
}

#[test]
fn test_commit_filter_names_a_dataset() {
    let dir = tempdir("commit-filter-dataset");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["import", &source, "--name", "cities_copy"]);
    run(&repo, &["commit", "-m", "Initial"]);

    let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    wc.execute_batch(
        "UPDATE cities SET population = 1 WHERE fid = 1;
         UPDATE cities_copy SET population = 2 WHERE fid = 1;",
    )
    .unwrap();
    drop(wc);

    let (_, stderr, success) = run(&repo, &["commit", "-m", "Cities only", "cities"]);
    assert!(success, "commit failed: {stderr}");

    let (stdout, stderr, success) = run(&repo, &["diff", "HEAD~1", "HEAD"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("cities/.table-dataset/feature/"),
        "cities not committed: {stdout}"
    );
    assert!(
        !stdout.contains("cities_copy"),
        "cities_copy committed: {stdout}"
    );

    let (stdout, stderr, success) = run(&repo, &["diff"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("--- cities_copy ---"),
        "cities_copy edit lost: {stdout}"
    );
    assert!(
        !stdout.contains("--- cities ---"),
        "cities still pending: {stdout}"
    );
}

#[test]
fn test_commit_filter_names_a_feature() {
    let dir = tempdir("commit-filter-feature");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    wc.execute_batch(
        "UPDATE cities SET population = 1 WHERE fid = 1;
         UPDATE cities SET population = 2 WHERE fid = 2;",
    )
    .unwrap();
    drop(wc);

    let (_, stderr, success) = run(&repo, &["commit", "-m", "Tokyo only", "cities:1"]);
    assert!(success, "commit failed: {stderr}");

    let json_path = dir.path().join("committed.geojson");
    let (_, stderr, success) = run(
        &repo,
        &[
            "export",
            "cities",
            json_path.to_str().unwrap(),
            "--ref",
            "HEAD",
        ],
    );
    assert!(success, "export failed: {stderr}");
    let exported: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&json_path).unwrap()).unwrap();
    let committed_population = |name: &str| {
        exported["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|feature| feature["properties"]["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing from {exported}"))["properties"]["population"]
            .clone()
    };
    assert_eq!(committed_population("Tokyo"), 1);
    assert_eq!(committed_population("Delhi"), 11034555);

    let (stdout, stderr, success) = run(&repo, &["diff"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("population: 11034555 → 2"),
        "Delhi edit lost: {stdout}"
    );
    assert!(
        !stdout.contains("13960000"),
        "Tokyo edit still pending: {stdout}"
    );
}

#[test]
fn test_remote_operations() {
    let dir = tempdir("remote");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Add remote
    let (stdout, _, success) = run(
        &repo,
        &["remote", "add", "origin", "https://example.com/repo.git"],
    );
    assert!(success);
    assert!(stdout.contains("Added remote"));

    // List remotes
    let (stdout, _, success) = run(&repo, &["remote", "ls"]);
    assert!(success);
    assert!(stdout.contains("origin"));
    assert!(stdout.contains("https://example.com/repo.git"));

    // Remove remote
    let (stdout, _, success) = run(&repo, &["remote", "remove", "origin"]);
    assert!(success);
    assert!(stdout.contains("Removed remote"));

    // List should be empty now
    let (stdout, _, success) = run(&repo, &["remote", "ls"]);
    assert!(success);
    assert!(stdout.contains("No remotes"));
}

#[test]
fn test_reset() {
    let dir = tempdir("reset");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "First"]);

    // Add a file
    fs::write(repo.join("extra.txt"), "test").unwrap();
    Command::new("git")
        .args(["add", "extra.txt"])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Second"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(repo.join("extra.txt").exists());

    // Reset
    let (stdout, _, success) = run(&repo, &["reset", "HEAD~1"]);
    assert!(success);
    assert!(stdout.contains("Reset to HEAD~1"));
    assert!(!repo.join("extra.txt").exists());
}

#[test]
fn test_checkout_creates_working_copy() {
    let dir = tempdir("checkout");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Import"]);

    // Remove working copy
    let wc = repo.join("repo.gpkg");
    let _ = fs::remove_file(&wc);

    // Checkout should recreate it
    let (stdout, stderr, success) = run(&repo, &["checkout"]);
    assert!(success, "checkout failed: {stderr}");
    assert!(stdout.contains("Checked out cities"));
    assert!(wc.exists());
}

#[test]
fn test_create_workingcopy_gpkg() {
    let dir = tempdir("create-wc");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Import"]);

    let wc_path = "custom.gpkg";
    let (stdout, stderr, success) = run(&repo, &["create-workingcopy", wc_path]);
    assert!(success, "create-workingcopy failed: {stderr}");
    assert!(stdout.contains("Created working copy"));
    assert!(repo.join(wc_path).exists());

    let config = fs::read_to_string(repo.join(".git/geogit/workingcopy.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&config).unwrap();
    assert_eq!(parsed["path"], wc_path);

    // later commands must read the configured working copy, not repo.gpkg
    let wc = rusqlite::Connection::open(repo.join(wc_path)).unwrap();
    wc.execute_batch("UPDATE cities SET population = 14000000 WHERE fid = 1;")
        .unwrap();
    drop(wc);

    let (stdout, stderr, success) = run(&repo, &["diff"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("population: 13960000 → 14000000"),
        "diff did not read {wc_path}: {stdout}"
    );
}

#[test]
fn test_create_workingcopy_rejects_postgis() {
    let dir = tempdir("create-wc-pg");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let (_, stderr, success) = run(&repo, &["create-workingcopy", "postgresql://x/y"]);
    assert!(!success, "postgis target should be refused");
    assert!(
        stderr.contains("PostGIS working copies are not supported"),
        "unexpected error: {stderr}"
    );
    assert!(!repo.join(".git/geogit/workingcopy.json").exists());
}

#[test]
fn test_conflicts_list_no_conflicts() {
    let dir = tempdir("conflicts");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "First"]);

    let (stdout, _, success) = run(&repo, &["conflicts"]);
    assert!(success);
    assert!(stdout.contains("No conflicts"));
}

#[test]
fn test_merge_and_conflict_resolution() {
    let dir = tempdir("merge");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Create initial commit
    fs::write(repo.join("file.txt"), "original").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Initial"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // Create branch and modify
    run(&repo, &["branch", "feature"]);
    run(&repo, &["switch", "feature"]);
    fs::write(repo.join("file.txt"), "feature-change").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Feature change"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // Switch back and modify same file
    run(&repo, &["switch", "master"]);
    fs::write(repo.join("file.txt"), "master-change").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Master change"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // Merge should create conflict
    let (stdout, _, _) = run(&repo, &["merge", "feature"]);
    assert!(
        stdout.contains("CONFLICT") || stdout.contains("conflict"),
        "expected conflict: {stdout}"
    );

    // List conflicts
    let (stdout, _, success) = run(&repo, &["conflicts"]);
    assert!(success);
    assert!(stdout.contains("file.txt"));

    // Resolve with --ours
    let (stdout, _, success) = run(&repo, &["resolve", "--ours"]);
    assert!(success);
    assert!(stdout.contains("Resolved"));

    // Merge --continue
    let (stdout, stderr, success) = run(&repo, &["merge", "--continue", "dummy"]);
    assert!(success, "merge continue failed: {stderr}");
    assert!(
        stdout.contains("commit") || stdout.contains("master"),
        "output: {stdout}"
    );
}

#[test]
fn test_resolve_ancestor_uses_merge_base() {
    let dir = tempdir("resolve-ancestor");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let commit = |content: &str, message: &str| {
        fs::write(repo.join("file.txt"), content).unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(&repo)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", message])
            .current_dir(&repo)
            .output()
            .unwrap();
    };

    commit("original", "Initial");

    // two commits on the branch, so MERGE_HEAD~1 is not the merge base
    run(&repo, &["branch", "feature"]);
    run(&repo, &["switch", "feature"]);
    commit("feature-first", "Feature first");
    commit("feature-second", "Feature second");

    run(&repo, &["switch", "master"]);
    commit("master-change", "Master change");

    let (stdout, _, _) = run(&repo, &["merge", "feature"]);
    assert!(
        stdout.to_lowercase().contains("conflict"),
        "expected conflict: {stdout}"
    );

    let (stdout, stderr, success) = run(&repo, &["resolve", "--with", "ancestor"]);
    assert!(success, "resolve failed: {stderr}");
    assert!(stdout.contains("Resolved"), "output: {stdout}");

    let resolved = fs::read_to_string(repo.join("file.txt")).unwrap();
    assert_eq!(resolved, "original", "expected the merge base content");
}

#[test]
fn test_resolve_with_file_writes_an_encoded_feature() {
    let dir = tempdir("resolve-with-file");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    let edit_population_and_commit = |population: i64, message: &str| {
        let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
        wc.execute(
            "UPDATE cities SET population = ?1 WHERE fid = 1",
            [population],
        )
        .unwrap();
        drop(wc);
        let (_, stderr, success) = run(&repo, &["commit", "-m", message]);
        assert!(success, "commit failed: {stderr}");
    };

    run(&repo, &["branch", "feature"]);
    run(&repo, &["switch", "feature"]);
    edit_population_and_commit(1, "Feature edit");
    run(&repo, &["switch", "master"]);
    edit_population_and_commit(2, "Master edit");

    let (stdout, _, _) = run(&repo, &["merge", "feature"]);
    assert!(
        stdout.to_lowercase().contains("conflict"),
        "expected conflict: {stdout}"
    );
    let (stdout, _, _) = run(&repo, &["conflicts"]);
    let conflict = stdout
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("cities/.table-dataset/feature/"))
        .unwrap_or_else(|| panic!("no feature conflict listed: {stdout}"))
        .to_string();

    let resolution = dir.path().join("resolution.geojson");
    fs::write(
        &resolution,
        r#"{"type": "Feature",
            "geometry": {"type": "Point", "coordinates": [139.7, 35.7]},
            "properties": {"fid": 1, "name": "Tokyo", "population": 3}}"#,
    )
    .unwrap();
    let (_, stderr, success) = run(
        &repo,
        &[
            "resolve",
            &conflict,
            "--with-file",
            resolution.to_str().unwrap(),
        ],
    );
    assert!(success, "resolve failed: {stderr}");

    let feature = stored_feature(&repo, &conflict);
    let expected_geometry =
        geogit_encoding::geometry::wkt_to_gpkg_bytes("POINT(139.7 35.7)").unwrap();
    assert_eq!(
        feature.values,
        vec![
            geogit_encoding::value::ColumnValue::Text("Tokyo".into()),
            geogit_encoding::value::ColumnValue::Integer(3),
            geogit_encoding::value::ColumnValue::Geometry(expected_geometry),
        ]
    );

    let (_, stderr, success) = run(&repo, &["merge", "--continue", "feature"]);
    assert!(success, "merge continue failed: {stderr}");
    let json_path = dir.path().join("out.geojson");
    let (_, stderr, success) = run(&repo, &["export", "cities", json_path.to_str().unwrap()]);
    assert!(success, "export failed: {stderr}");
    let exported: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&json_path).unwrap()).unwrap();
    let tokyo = exported["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["properties"]["name"] == "Tokyo")
        .expect("Tokyo feature");
    assert_eq!(tokyo["properties"]["population"], 3);
    assert_eq!(tokyo["geometry"]["coordinates"][0], 139.7);
}

#[test]
fn test_restore() {
    let dir = tempdir("restore");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    // Modify the schema file
    let schema_path = repo.join("cities/.table-dataset/meta/schema.json");
    let original = fs::read_to_string(&schema_path).unwrap();
    fs::write(&schema_path, "corrupted").unwrap();

    // Restore from HEAD
    let (stdout, stderr, success) = run(&repo, &["restore", "cities", "--source", "HEAD"]);
    assert!(success, "restore failed: {stderr}");
    assert!(stdout.contains("Restored cities"));

    // Verify restored (normalize line endings for cross-platform)
    let restored = fs::read_to_string(&schema_path).unwrap();
    assert_eq!(
        restored.replace("\r\n", "\n"),
        original.replace("\r\n", "\n")
    );
}

#[test]
fn test_spatial_filter_checkout() {
    let dir = tempdir("spatial-filter");
    let repo = dir.path().join("repo");
    run(
        dir.path(),
        &[
            "init",
            repo.to_str().unwrap(),
            "--spatial-filter",
            "0,0,1,1",
        ],
    );
    setup_git_config(&repo);

    // Verify filter file
    let filter_path = repo.join(".git/geogit/spatial-filter.json");
    assert!(filter_path.exists());
    let content = fs::read_to_string(&filter_path).unwrap();
    assert!(content.contains("0,0,1,1"));
}

#[test]
fn test_spatial_filter_excludes_features_outside_the_bbox() {
    let dir = tempdir("spatial-filter-excludes");
    let repo = dir.path().join("repo");
    // holds Tokyo, leaves out Delhi and Shanghai
    run(
        dir.path(),
        &[
            "init",
            repo.to_str().unwrap(),
            "--spatial-filter",
            "130,30,140,40",
        ],
    );
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (_, stderr, success) = run(&repo, &["import", &source]);
    assert!(success, "import failed: {stderr}");

    let working_copy = repo.join("repo.gpkg");
    let working_copy_names = || -> Vec<String> {
        rusqlite::Connection::open(&working_copy)
            .unwrap()
            .prepare("SELECT name FROM cities ORDER BY fid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|name| name.unwrap())
            .collect()
    };
    assert_eq!(working_copy_names(), vec!["Tokyo".to_string()]);

    let (_, stderr, success) = run(&repo, &["commit", "-m", "Import"]);
    assert!(success, "commit failed: {stderr}");
    assert_eq!(
        feature_paths(&repo, "cities").len(),
        3,
        "the tree keeps every feature"
    );

    fs::remove_file(&working_copy).unwrap();
    let (_, stderr, success) = run(&repo, &["checkout"]);
    assert!(success, "checkout failed: {stderr}");
    assert_eq!(working_copy_names(), vec!["Tokyo".to_string()]);
}

fn repo_with_cities(dir: &TempDir, init_args: &[&str], import_args: &[&str]) -> PathBuf {
    let repo = dir.path().join("repo");
    let mut args = vec!["init", repo.to_str().unwrap()];
    args.extend(init_args);
    run(dir.path(), &args);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let mut args = vec!["import", source.as_str()];
    args.extend(import_args);
    succeed(&repo, &args);
    succeed(&repo, &["commit", "-m", "Import"]);
    repo
}

fn succeed(repo: &Path, args: &[&str]) -> String {
    let (stdout, stderr, success) = run(repo, args);
    assert!(success, "{args:?} failed: {stdout}{stderr}");
    stdout
}

fn refused(repo: &Path, args: &[&str]) -> String {
    let (stdout, stderr, success) = run(repo, args);
    assert!(!success, "{args:?} was not refused: {stdout}");
    stderr
}

fn edit_working_copy(repo: &Path, sql: &str) {
    rusqlite::Connection::open(repo.join("repo.gpkg"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

fn working_copy_population(repo: &Path, table: &str, fid: i64) -> Option<i64> {
    rusqlite::Connection::open(repo.join("repo.gpkg"))
        .unwrap()
        .prepare(&format!("SELECT population FROM {table} WHERE fid = ?1"))
        .unwrap()
        .query_map([fid], |row| row.get(0))
        .unwrap()
        .next()
        .map(|population| population.unwrap())
}

fn committed_populations(repo: &Path, dataset: &str) -> Vec<(i64, i64)> {
    let csv_path = repo.parent().unwrap().join("committed.csv");
    succeed(
        repo,
        &[
            "export",
            dataset,
            csv_path.to_str().unwrap(),
            "--ref",
            "HEAD",
        ],
    );
    let mut reader = csv::Reader::from_path(&csv_path).unwrap();
    let headers = reader.headers().unwrap().clone();
    let column = |name: &str| headers.iter().position(|header| header == name).unwrap();
    let (fid, population) = (column("fid"), column("population"));
    let mut populations: Vec<(i64, i64)> = reader
        .records()
        .map(|record| {
            let record = record.unwrap();
            (
                record[fid].parse().unwrap(),
                record[population].parse().unwrap(),
            )
        })
        .collect();
    populations.sort();
    populations
}

#[test]
fn test_commands_that_rebuild_the_working_copy_refuse_uncommitted_edits() {
    let dir = tempdir("uncommitted-edits");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["branch", "other"]);
    edit_working_copy(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");

    for args in [
        &["switch", "other"][..],
        &["merge", "other"],
        &["pull"],
        &["checkout"],
        &["create-workingcopy", "second.gpkg"],
    ] {
        let stderr = refused(&repo, args);
        assert!(stderr.contains("uncommitted edits in cities"), "{stderr}");
        assert_eq!(working_copy_population(&repo, "cities", 1), Some(5));
    }

    succeed(&repo, &["switch", "-c", "edits"]);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(5));
    succeed(&repo, &["reset"]);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(13960000));
}

#[test]
fn test_restore_leaves_edits_to_other_datasets() {
    let dir = tempdir("restore-one");
    let repo = repo_with_cities(&dir, &[], &[]);
    let source = format!("GPKG:{}", dir.path().join("data.gpkg").display());
    succeed(&repo, &["import", &source, "--name", "towns"]);
    succeed(&repo, &["commit", "-m", "Towns"]);
    edit_working_copy(
        &repo,
        "UPDATE cities SET population = 5; UPDATE towns SET population = 6;
         INSERT INTO cities (name, population) VALUES ('Osaka', 7);",
    );

    succeed(&repo, &["restore", "cities"]);

    assert_eq!(working_copy_population(&repo, "cities", 1), Some(13960000));
    assert_eq!(working_copy_population(&repo, "cities", 4), None);
    assert_eq!(working_copy_population(&repo, "towns", 1), Some(6));
    let status = succeed(&repo, &["status"]);
    assert!(
        status.contains("towns/") && !status.contains("cities/"),
        "{status}"
    );
}

#[test]
fn test_create_workingcopy_leaves_an_existing_file_alone() {
    let dir = tempdir("create-wc-existing");
    let repo = repo_with_cities(&dir, &[], &[]);
    let existing = dir.path().join("data.gpkg");
    let before = fs::read(&existing).unwrap();

    let stderr = refused(&repo, &["create-workingcopy", existing.to_str().unwrap()]);

    assert!(stderr.contains("already exists"), "{stderr}");
    assert_eq!(fs::read(&existing).unwrap(), before);
}

fn repo_with_conflicted_merge(dir: &TempDir, feature_edit: &str, master_edit: &str) -> PathBuf {
    let repo = repo_with_cities(dir, &[], &[]);
    succeed(&repo, &["switch", "-c", "feature"]);
    edit_working_copy(&repo, feature_edit);
    succeed(&repo, &["commit", "-m", "Feature edit"]);
    succeed(&repo, &["switch", "master"]);
    edit_working_copy(&repo, master_edit);
    succeed(&repo, &["commit", "-m", "Master edit"]);
    let stdout = succeed(&repo, &["merge", "feature"]);
    assert!(stdout.contains("Conflicts:"), "{stdout}");
    repo
}

#[test]
fn test_conflicted_merge_keeps_the_edits_of_the_other_side() {
    let dir = tempdir("merge-keeps-theirs");
    let repo = repo_with_conflicted_merge(
        &dir,
        "UPDATE cities SET population = 11 WHERE fid = 1;
         UPDATE cities SET population = 12 WHERE fid = 2;",
        "UPDATE cities SET population = 21 WHERE fid = 1;",
    );

    let stderr = refused(&repo, &["commit", "-m", "Too early"]);
    assert!(stderr.contains("merge is in progress"), "{stderr}");
    let stderr = refused(&repo, &["resolve"]);
    assert!(stderr.contains("--theirs"), "{stderr}");

    succeed(&repo, &["resolve", "--theirs"]);
    succeed(&repo, &["merge", "--continue"]);

    let merged = [(1, 11), (2, 12), (3, 24870895)];
    assert_eq!(committed_populations(&repo, "cities"), merged);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(11));
    assert_eq!(working_copy_population(&repo, "cities", 2), Some(12));
}

#[test]
fn test_merge_continue_refuses_edits_made_during_the_merge() {
    let dir = tempdir("merge-edits");
    let repo = repo_with_conflicted_merge(
        &dir,
        "UPDATE cities SET population = 11 WHERE fid = 1",
        "UPDATE cities SET population = 21 WHERE fid = 1",
    );
    edit_working_copy(&repo, "UPDATE cities SET population = 33 WHERE fid = 3");
    succeed(&repo, &["resolve", "--ours"]);

    let stderr = refused(&repo, &["merge", "--continue"]);
    assert!(stderr.contains("cities changed"), "{stderr}");

    succeed(&repo, &["merge", "--abort"]);
    succeed(&repo, &["commit", "-m", "Edit made during the merge"]);
    assert_eq!(
        committed_populations(&repo, "cities"),
        [(1, 21), (2, 11034555), (3, 33)]
    );
}

#[test]
fn test_resolve_removes_a_feature_the_chosen_side_deleted() {
    let dir = tempdir("resolve-deleted");
    let repo = repo_with_conflicted_merge(
        &dir,
        "DELETE FROM cities WHERE fid = 1",
        "UPDATE cities SET population = 21 WHERE fid = 1",
    );

    succeed(&repo, &["resolve", "--theirs"]);
    succeed(&repo, &["merge", "--continue"]);

    assert_eq!(
        committed_populations(&repo, "cities"),
        [(2, 11034555), (3, 24870895)]
    );
}

#[test]
fn test_new_features_never_replace_ones_hidden_by_the_spatial_filter() {
    let dir = tempdir("filter-keys");
    // holds Tokyo, leaves out Delhi and Shanghai
    let repo = repo_with_cities(&dir, &["--spatial-filter", "130,30,140,40"], &[]);
    let everything = [(1, 13960000), (2, 11034555), (3, 24870895), (4, 7)];

    edit_working_copy(
        &repo,
        "INSERT INTO cities (name, population) VALUES ('Osaka', 7)",
    );
    succeed(&repo, &["commit", "-m", "Osaka"]);
    assert_eq!(committed_populations(&repo, "cities"), everything);

    edit_working_copy(
        &repo,
        "INSERT INTO cities (fid, name, population) VALUES (2, 'Kyoto', 8)",
    );
    let stderr = refused(&repo, &["commit", "-m", "Kyoto"]);
    assert!(stderr.contains("already has a feature 2"), "{stderr}");
    assert_eq!(committed_populations(&repo, "cities"), everything);
}

#[test]
fn test_commit_replaces_a_feature_deleted_and_added_again() {
    let dir = tempdir("delete-insert");
    let repo = repo_with_cities(&dir, &[], &[]);
    edit_working_copy(
        &repo,
        "DELETE FROM cities WHERE fid = 1;
         INSERT INTO cities (fid, name, population) VALUES (1, 'Edo', 1);",
    );

    succeed(&repo, &["commit", "-m", "Edo"]);

    assert_eq!(
        committed_populations(&repo, "cities"),
        [(1, 1), (2, 11034555), (3, 24870895)]
    );
}

#[test]
fn test_edits_to_a_dataset_with_a_slash_in_its_name_are_committed() {
    let dir = tempdir("slash-name");
    let repo = repo_with_cities(&dir, &[], &["--name", "county/cities"]);
    edit_working_copy(
        &repo,
        "UPDATE county_cities SET population = 5 WHERE fid = 1",
    );
    let status = succeed(&repo, &["status"]);
    assert!(status.contains("county/cities/"), "{status}");

    succeed(&repo, &["commit", "-m", "Edit"]);

    assert_eq!(
        committed_populations(&repo, "county/cities"),
        [(1, 5), (2, 11034555), (3, 24870895)]
    );
}

#[test]
fn test_a_cloned_repository_cannot_choose_the_working_copy_path() {
    let dir = tempdir("cloned-config");
    let repo = repo_with_cities(&dir, &["--spatial-filter", "130,30,140,40"], &[]);
    let victim = dir.path().join("notes.txt");
    fs::write(&victim, "notes").unwrap();
    fs::create_dir(repo.join(".geogit")).unwrap();
    fs::write(
        repo.join(".geogit/workingcopy.json"),
        serde_json::json!({ "path": victim }).to_string(),
    )
    .unwrap();
    succeed(&repo, &["commit", "-m", "Config"]);
    succeed(&repo, &["branch", "other"]);

    let clone = dir.path().join("clone");
    succeed(
        dir.path(),
        &["clone", repo.to_str().unwrap(), clone.to_str().unwrap()],
    );
    succeed(&clone, &["checkout"]);
    succeed(&clone, &["switch", "other"]);

    assert_eq!(fs::read_to_string(&victim).unwrap(), "notes");
    let rows: i64 = rusqlite::Connection::open(clone.join("clone.gpkg"))
        .unwrap()
        .query_row("SELECT count(*) FROM cities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        rows, 3,
        "a spatial filter stays in the repository it was set in"
    );
}

fn empty_repo(dir: &TempDir) -> PathBuf {
    let repo = dir.path().join("repo");
    succeed(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);
    repo
}

fn test_gpkg_changed_by(dir: &TempDir, file_name: &str, sql: &str) -> String {
    let path = dir.path().join(file_name);
    create_test_gpkg(&path);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    format!("GPKG:{}", path.display())
}

fn exported_geojson(repo: &Path, dataset: &str) -> Vec<serde_json::Value> {
    let path = repo.parent().unwrap().join("exported.geojson");
    succeed(repo, &["export", dataset, path.to_str().unwrap()]);
    let collection: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    collection["features"].as_array().unwrap().clone()
}

#[test]
fn test_import_shapefile_keeps_every_part_and_hole() {
    use shapefile::PolygonRing::{Inner, Outer};
    let dir = tempdir("import-shp-multipart");
    let repo = empty_repo(&dir);
    let square = |min: f64, max: f64| {
        [(min, min), (min, max), (max, max), (max, min), (min, min)]
            .map(|(x, y)| shapefile::Point::new(x, y))
            .to_vec()
    };
    let shp = dir.path().join("islands.shp");
    let table = shapefile::dbase::TableWriterBuilder::new()
        .add_character_field(shapefile::dbase::FieldName::try_from("name").unwrap(), 50);
    let mut writer = shapefile::Writer::from_path(&shp, table).unwrap();
    let mut record = shapefile::dbase::Record::default();
    record.insert(
        "name".to_string(),
        shapefile::dbase::FieldValue::Character(Some("islands".to_string())),
    );
    // the hole belongs to the first island although it follows the second
    let islands = shapefile::Polygon::with_rings(vec![
        Outer(square(0.0, 10.0)),
        Outer(square(20.0, 30.0)),
        Inner(square(4.0, 6.0)),
    ]);
    writer.write_shape_and_record(&islands, &record).unwrap();
    drop(writer);

    let (_, stderr, success) = run(&repo, &["import", &format!("SHP:{}", shp.display())]);
    assert!(success, "{stderr}");
    assert!(stderr.contains("no .prj"), "{stderr}");

    let geometry = &exported_geojson(&repo, "islands")[0]["geometry"];
    assert_eq!(geometry["type"], "MultiPolygon");
    let rings_per_part: Vec<usize> = geometry["coordinates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part.as_array().unwrap().len())
        .collect();
    assert_eq!(rings_per_part, [2, 1]);
}

#[test]
fn test_import_over_a_dataset_needs_replace() {
    let dir = tempdir("import-replace");
    let repo = repo_with_cities(&dir, &[], &[]);
    let source = test_gpkg_changed_by(
        &dir,
        "newer.gpkg",
        "DELETE FROM cities WHERE fid = 2;
         UPDATE cities SET population = 5 WHERE fid = 1;",
    );

    let stderr = refused(&repo, &["import", &source]);
    assert!(stderr.contains("--replace"), "{stderr}");

    succeed(&repo, &["import", &source, "--replace"]);
    succeed(&repo, &["commit", "-m", "Newer"]);
    assert_eq!(
        committed_populations(&repo, "cities"),
        [(1, 5), (3, 24870895)]
    );
    let changed = succeed(&repo, &["diff", "HEAD~1", "HEAD", "--stat"]);
    assert!(
        changed.contains("cities: 0 added, 1 modified, 1 deleted"),
        "{changed}"
    );
}

#[test]
fn test_import_refuses_one_name_for_two_tables() {
    let dir = tempdir("import-two-tables");
    let repo = empty_repo(&dir);
    let source = test_gpkg_changed_by(
        &dir,
        "two.gpkg",
        "CREATE TABLE towns (fid INTEGER PRIMARY KEY, name TEXT);
         INSERT INTO gpkg_contents (table_name, data_type) VALUES ('towns', 'attributes');",
    );

    let stderr = refused(&repo, &["import", &source, "--name", "places"]);

    assert!(stderr.contains("cities, towns"), "{stderr}");
    assert!(!repo.join("places").exists());
}

#[test]
fn test_changing_a_primary_key_moves_the_feature() {
    let dir = tempdir("change-key");
    let repo = repo_with_cities(&dir, &[], &[]);
    edit_working_copy(&repo, "UPDATE cities SET fid = 9 WHERE fid = 1");

    succeed(&repo, &["commit", "-m", "Move"]);

    assert_eq!(
        committed_populations(&repo, "cities"),
        [(2, 11034555), (3, 24870895), (9, 13960000)]
    );
}

#[test]
fn test_diff_reads_ranges_and_refuses_bad_refs() {
    let dir = tempdir("diff-refs");
    let repo = repo_with_cities(&dir, &[], &[]);
    edit_working_copy(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");
    succeed(&repo, &["commit", "-m", "Edit"]);

    let stdout = succeed(&repo, &["diff", "HEAD~1..HEAD", "--stat"]);
    assert!(stdout.contains("1 modified"), "{stdout}");
    refused(&repo, &["diff", "master", "no-such-branch"]);
    let stderr = refused(&repo, &["diff", "HEAD~1"]);
    assert!(stderr.contains("HEAD~1..HEAD"), "{stderr}");
}

#[test]
fn test_export_over_an_older_export_drops_deleted_features() {
    let dir = tempdir("export-twice");
    let repo = repo_with_cities(&dir, &[], &[]);
    let exported = dir.path().join("exported.gpkg");
    succeed(&repo, &["export", "cities", exported.to_str().unwrap()]);
    edit_working_copy(&repo, "DELETE FROM cities WHERE fid = 2");
    succeed(&repo, &["commit", "-m", "Delete"]);

    succeed(&repo, &["export", "cities", exported.to_str().unwrap()]);

    let rows: i64 = rusqlite::Connection::open(&exported)
        .unwrap()
        .query_row("SELECT count(*) FROM cities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 2);
}

#[test]
fn test_layer_with_a_dash_a_text_key_and_dates_round_trips() {
    let dir = tempdir("odd-layer");
    let repo = empty_repo(&dir);
    let source = test_gpkg_changed_by(
        &dir,
        "roads.gpkg",
        "CREATE TABLE \"joe's roads-2024\" (code TEXT PRIMARY KEY, opened DATE, seen DATETIME);
         INSERT INTO \"joe's roads-2024\" VALUES ('A1', '2024-05-06', '2024-05-06T07:08:09Z');
         DELETE FROM gpkg_geometry_columns;
         UPDATE gpkg_contents SET table_name = 'joe''s roads-2024', identifier = 'roads';
         DROP TABLE cities;",
    );
    succeed(&repo, &["import", &source]);
    succeed(&repo, &["commit", "-m", "Roads"]);

    let working_copy = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let types: Vec<String> = working_copy
        .prepare("SELECT type FROM pragma_table_info('joe''s roads-2024')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|column_type| column_type.unwrap())
        .collect();
    assert_eq!(types, ["TEXT", "DATE", "DATETIME"]);
    drop(working_copy);

    edit_working_copy(
        &repo,
        "INSERT INTO \"joe's roads-2024\" VALUES ('B2', '2025-01-02', NULL)",
    );
    succeed(&repo, &["commit", "-m", "B2"]);
    let mut codes: Vec<String> = exported_geojson(&repo, "joe's roads-2024")
        .iter()
        .map(|feature| feature["properties"]["code"].as_str().unwrap().to_string())
        .collect();
    codes.sort();
    assert_eq!(codes, ["A1", "B2"]);
}

#[test]
fn test_geojson_export_refuses_projected_coordinates() {
    let dir = tempdir("geojson-crs");
    let repo = empty_repo(&dir);
    let source = test_gpkg_changed_by(
        &dir,
        "projected.gpkg",
        "INSERT INTO gpkg_spatial_ref_sys VALUES ('NZTM', 2193, 'EPSG', 2193, 'PROJCS[\"NZTM\"]', NULL);
         UPDATE gpkg_geometry_columns SET srs_id = 2193;",
    );
    succeed(&repo, &["import", &source]);

    let json = dir.path().join("out.geojson");
    let stderr = refused(&repo, &["export", "cities", json.to_str().unwrap()]);

    assert!(stderr.contains("EPSG:2193"), "{stderr}");
    assert!(!json.exists());
}

#[test]
fn test_renaming_a_column_keeps_its_stored_values() {
    let dir = tempdir("rename-column");
    let repo = repo_with_cities(&dir, &[], &[]);
    edit_working_copy(
        &repo,
        "ALTER TABLE cities RENAME COLUMN population TO people;
         UPDATE cities SET name = 'Edo' WHERE fid = 1;",
    );

    succeed(&repo, &["commit", "-m", "Rename"]);

    assert_eq!(
        committed_populations(&repo, "cities"),
        [(1, 13960000), (2, 11034555), (3, 24870895)]
    );
    let names: Vec<String> = exported_geojson(&repo, "cities")
        .iter()
        .map(|feature| feature["properties"]["name"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains(&"Edo".to_string()), "{names:?}");
}

#[test]
fn test_commit_refuses_edits_to_an_outdated_working_copy() {
    let dir = tempdir("outdated-wc");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["switch", "-c", "feature"]);
    edit_working_copy(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");
    succeed(&repo, &["commit", "-m", "Feature"]);

    let switched = Command::new("git")
        .args(["switch", "master"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(switched.status.success());
    let status = succeed(&repo, &["status"]);
    assert!(status.contains("cities/ is out of date"), "{status}");
    edit_working_copy(&repo, "UPDATE cities SET name = 'Edo' WHERE fid = 1");
    let stderr = refused(&repo, &["commit", "-m", "Edo"]);
    assert!(stderr.contains("git changed cities"), "{stderr}");

    succeed(&repo, &["reset"]);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(13960000));
    let status = succeed(&repo, &["status"]);
    assert!(!status.contains("out of date"), "{status}");
}

#[test]
fn test_lfs_commands_graceful() {
    // LFS commands should not crash even without git-lfs installed
    let dir = tempdir("lfs");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    fs::write(repo.join("dummy.txt"), "x").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Init"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // These should not crash (may fail gracefully)
    let (_, _, _) = run(&repo, &["lfs+", "ls-files"]);
    let (_, _, _) = run(&repo, &["lfs+", "gc"]);
    // Just verify no panic
}

#[test]
fn test_diff_working_copy() {
    let dir = tempdir("diff-wc");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    // Diff should show clean
    let (stdout, _, success) = run(&repo, &["diff"]);
    assert!(success);
    assert!(
        stdout.contains("clean") || stdout.contains("No differences") || stdout.is_empty(),
        "expected clean diff: {stdout}"
    );
}

#[test]
fn test_diff_working_copy_shows_values() {
    let dir = tempdir("diff-wc-values");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    run(&repo, &["commit", "-m", "Initial"]);

    // edit the working copy the way a GIS client would
    let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    wc.execute_batch(
        "UPDATE cities SET population = 14000000 WHERE fid = 1;
         INSERT INTO cities (fid, name, population) VALUES (4, 'Osaka', 2750000);
         DELETE FROM cities WHERE fid = 2;",
    )
    .unwrap();
    drop(wc);

    let (stdout, stderr, success) = run(&repo, &["diff"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("population: 13960000 → 14000000"),
        "update values missing: {stdout}"
    );
    assert!(stdout.contains("Osaka"), "insert values missing: {stdout}");
    assert!(stdout.contains("- 2"), "delete pk missing: {stdout}");

    // committing the same changes must carry the values into the tree
    let (_, stderr, success) = run(&repo, &["commit", "-m", "Edits"]);
    assert!(success, "commit failed: {stderr}");
    let csv_path = dir.path().join("out.csv");
    let (_, stderr, success) = run(&repo, &["export", "cities", csv_path.to_str().unwrap()]);
    assert!(success, "export failed: {stderr}");
    let csv = fs::read_to_string(&csv_path).unwrap();
    assert!(csv.contains("14000000"), "committed value missing: {csv}");
    assert!(csv.contains("Osaka"), "committed insert missing: {csv}");
    assert!(
        !csv.contains("Delhi"),
        "deleted feature still present: {csv}"
    );
}

#[test]
fn test_diff_filters_restrict_the_diff_to_named_datasets() {
    let dir = tempdir("diff-filters");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    run(&repo, &["import", &source]);
    let towns_gpkg = dir.path().join("towns.gpkg");
    create_test_gpkg(&towns_gpkg);
    rusqlite::Connection::open(&towns_gpkg)
        .unwrap()
        .execute("UPDATE gpkg_contents SET identifier = 'Towns'", [])
        .unwrap();
    let towns_source = format!("GPKG:{}", towns_gpkg.display());
    let (_, stderr, success) = run(&repo, &["import", &towns_source, "--name", "towns"]);
    assert!(success, "import failed: {stderr}");
    run(&repo, &["commit", "-m", "Initial"]);

    let wc = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    wc.execute_batch(
        "UPDATE cities SET population = 1 WHERE fid = 1;
         UPDATE towns SET population = 2 WHERE fid = 1;",
    )
    .unwrap();
    drop(wc);

    let (stdout, stderr, success) = run(&repo, &["diff", "--", "towns"]);
    assert!(success, "diff failed: {stderr}");
    assert!(stdout.contains("--- towns ---"), "towns missing: {stdout}");
    assert!(
        !stdout.contains("cities"),
        "cities not filtered out: {stdout}"
    );

    let (_, stderr, success) = run(&repo, &["commit", "-m", "Edits"]);
    assert!(success, "commit failed: {stderr}");
    let (stdout, stderr, success) = run(&repo, &["diff", "HEAD~1", "HEAD", "--", "towns"]);
    assert!(success, "diff failed: {stderr}");
    assert!(
        stdout.contains("towns/.table-dataset/feature/"),
        "towns missing: {stdout}"
    );
    assert!(
        !stdout.contains("cities"),
        "cities not filtered out: {stdout}"
    );
}

#[test]
fn test_import_nonexistent_file() {
    let dir = tempdir("import-error");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);

    let (_, stderr, success) = run(&repo, &["import", "GPKG:nonexistent.gpkg"]);
    assert!(!success);
    // Error may appear on stdout or stderr depending on anyhow formatting
    let _ = stderr;
}

#[test]
fn test_resolve_unknown_strategy() {
    let dir = tempdir("resolve-err");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    fs::write(repo.join("dummy.txt"), "x").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Init"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // No conflicts => should say "No conflicts to resolve"
    let (stdout, _, success) = run(&repo, &["resolve", "--with", "ours"]);
    assert!(success);
    assert!(stdout.contains("No conflicts"));
}

#[test]
fn test_clone_url_parsing() {
    // Just test that clone parses the destination correctly (will fail on connect)
    let dir = tempdir("clone-parse");
    let (_, _, success) = run(
        dir.path(),
        &["clone", "https://invalid.example.com/repo.git"],
    );
    // This will fail because the URL is unreachable, but it shouldn't panic
    assert!(!success);
}

#[test]
fn test_merge_continue_no_conflicts() {
    let dir = tempdir("merge-cont");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    fs::write(repo.join("test.txt"), "hello").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "First"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // merge --continue without a merge in progress should fail
    let (_, stderr, success) = run(&repo, &["merge", "--continue", "dummy"]);
    // Should either succeed (nothing to do) or fail gracefully
    let _ = (success, stderr);
}

#[test]
fn test_merge_abort() {
    let dir = tempdir("merge-abort");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    fs::write(repo.join("test.txt"), "hello").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "First"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // merge --abort without a merge is an error but shouldn't panic
    let (_, _, _) = run(&repo, &["merge", "--abort", "dummy"]);
}

#[test]
fn test_full_workflow() {
    // End-to-end: init -> import -> commit -> branch -> switch -> modify -> commit -> merge
    let dir = tempdir("workflow");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Import
    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    let source = format!("GPKG:{}", gpkg.display());
    let (_, _, success) = run(&repo, &["import", &source]);
    assert!(success);

    // Commit
    let (_, _, success) = run(&repo, &["commit", "-m", "Initial import"]);
    assert!(success);

    // Create and switch branch
    let (_, _, success) = run(&repo, &["switch", "-c", "edit-branch"]);
    assert!(success);

    // Add a file on the branch
    fs::write(repo.join("notes.txt"), "branch notes").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Branch commit"])
        .current_dir(&repo)
        .output()
        .unwrap();

    // Switch back and merge (no conflict)
    run(&repo, &["switch", "master"]);
    let (stdout, _, success) = run(&repo, &["merge", "edit-branch"]);
    assert!(success, "merge should succeed: {stdout}");

    // Verify file is present
    assert!(repo.join("notes.txt").exists());

    // Log should show both commits
    let (stdout, _, _) = run(&repo, &["log", "--oneline"]);
    assert!(
        stdout.contains("Initial import")
            || stdout.contains("Branch commit")
            || stdout.contains("Merge")
    );
}

// ─── File Dataset Tests ──────────────────────────────────────────────────────

#[test]
fn test_files_add_and_ls() {
    let dir = tempdir("files_add");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Create test files
    let doc = dir.path().join("readme.md");
    fs::write(&doc, "# Hello\nThis is a document.").unwrap();

    let (stdout, _, success) = run(&repo, &["files", "add", doc.to_str().unwrap()]);
    assert!(success, "files add should succeed: {stdout}");
    assert!(stdout.contains("Added: files/readme.md"));

    // List files
    let (stdout, _, success) = run(&repo, &["files", "ls"]);
    assert!(success);
    assert!(stdout.contains("readme.md"));

    // File should exist on disk
    assert!(repo.join("files/.file-dataset/files/readme.md").exists());
}

#[test]
fn test_files_add_custom_dataset() {
    let dir = tempdir("files_custom");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let doc = dir.path().join("spec.pdf");
    fs::write(&doc, "fake PDF content").unwrap();

    let (stdout, _, success) = run(
        &repo,
        &[
            "files",
            "add",
            "--dataset",
            "documents",
            doc.to_str().unwrap(),
        ],
    );
    assert!(success, "files add with custom dataset: {stdout}");
    assert!(stdout.contains("Added: documents/spec.pdf"));

    // List only that dataset
    let (stdout, _, success) = run(&repo, &["files", "ls", "--dataset", "documents"]);
    assert!(success);
    assert!(stdout.contains("spec.pdf"));
}

#[test]
fn test_files_rm() {
    let dir = tempdir("files_rm");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let doc = dir.path().join("temp.txt");
    fs::write(&doc, "temporary").unwrap();
    run(&repo, &["files", "add", doc.to_str().unwrap()]);

    let (stdout, _, success) = run(&repo, &["files", "rm", "temp.txt"]);
    assert!(success, "files rm should succeed: {stdout}");
    assert!(stdout.contains("Removed: files/temp.txt"));

    // File should be gone
    assert!(!repo.join("files/.file-dataset/files/temp.txt").exists());
}

#[test]
fn test_files_commit_and_version() {
    let dir = tempdir("files_version");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let doc = dir.path().join("notes.txt");
    fs::write(&doc, "Version 1").unwrap();
    run(&repo, &["files", "add", doc.to_str().unwrap()]);

    let (_, _, success) = run(&repo, &["commit", "-m", "Add notes"]);
    assert!(success);

    // Update the file
    fs::write(
        repo.join("files/.file-dataset/files/notes.txt"),
        "Version 2",
    )
    .unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .output()
        .unwrap();
    let (_, _, success) = run(&repo, &["commit", "-m", "Update notes"]);
    assert!(success);

    // Log should show both commits
    let (stdout, _, _) = run(&repo, &["log", "--oneline"]);
    assert!(stdout.contains("Add notes"));
    assert!(stdout.contains("Update notes"));
}

#[test]
fn test_files_in_data_ls() {
    let dir = tempdir("files_data_ls");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let doc = dir.path().join("doc.txt");
    fs::write(&doc, "content").unwrap();
    run(&repo, &["files", "add", doc.to_str().unwrap()]);

    let (stdout, _, success) = run(&repo, &["data", "ls"]);
    assert!(success);
    assert!(stdout.contains("files (file)"));
}

// ─── Metadata Tests ──────────────────────────────────────────────────────────

#[test]
fn test_metadata_set_and_show() {
    let dir = tempdir("metadata");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Import a dataset
    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    run(&repo, &["import", &format!("GPKG:{}", gpkg.display())]);

    // Create XML metadata file
    let meta_file = dir.path().join("metadata.xml");
    fs::write(
        &meta_file,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gmd:MD_Metadata xmlns:gmd="http://www.isotc211.org/2005/gmd">
  <gmd:identificationInfo>
    <gmd:title>Cities of the World</gmd:title>
  </gmd:identificationInfo>
</gmd:MD_Metadata>"#,
    )
    .unwrap();

    // Set metadata
    let (stdout, _, success) = run(
        &repo,
        &["metadata", "set", "cities", meta_file.to_str().unwrap()],
    );
    assert!(success, "metadata set should succeed: {stdout}");
    assert!(stdout.contains("Metadata set"));

    // Show metadata
    let (stdout, _, success) = run(&repo, &["metadata", "show", "cities"]);
    assert!(success);
    assert!(stdout.contains("MD_Metadata"));
    assert!(stdout.contains("Cities of the World"));

    // data info should show has metadata
    let (stdout, _, _) = run(&repo, &["data", "info", "cities"]);
    assert!(stdout.contains("Has metadata: yes"));
}

#[test]
fn test_metadata_invalid_xml() {
    let dir = tempdir("metadata_invalid");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    run(&repo, &["import", &format!("GPKG:{}", gpkg.display())]);

    let bad_file = dir.path().join("not_xml.txt");
    fs::write(&bad_file, "This is not XML at all").unwrap();

    let (_, _, success) = run(
        &repo,
        &["metadata", "set", "cities", bad_file.to_str().unwrap()],
    );
    assert!(!success, "should reject non-XML content");
}

#[test]
fn test_metadata_nonexistent_dataset() {
    let dir = tempdir("metadata_nodata");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let meta_file = dir.path().join("m.xml");
    fs::write(&meta_file, "<root/>").unwrap();

    let (_, _, success) = run(
        &repo,
        &["metadata", "set", "nope", meta_file.to_str().unwrap()],
    );
    assert!(!success, "should fail for nonexistent dataset");
}

// ─── License Tests ───────────────────────────────────────────────────────────

#[test]
fn test_license_set_and_show_text() {
    let dir = tempdir("license_text");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    run(&repo, &["import", &format!("GPKG:{}", gpkg.display())]);

    let license_file = dir.path().join("LICENSE.txt");
    fs::write(
        &license_file,
        "Creative Commons Attribution 4.0 International (CC BY 4.0)",
    )
    .unwrap();

    let (stdout, _, success) = run(
        &repo,
        &["license", "set", "cities", license_file.to_str().unwrap()],
    );
    assert!(success, "license set should succeed: {stdout}");
    assert!(stdout.contains("License set"));

    let (stdout, _, success) = run(&repo, &["license", "show", "cities"]);
    assert!(success);
    assert!(stdout.contains("CC BY 4.0"));

    // data info should show has license
    let (stdout, _, _) = run(&repo, &["data", "info", "cities"]);
    assert!(stdout.contains("Has license: yes"));
}

#[test]
fn test_license_set_xml() {
    let dir = tempdir("license_xml");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let gpkg = dir.path().join("data.gpkg");
    create_test_gpkg(&gpkg);
    run(&repo, &["import", &format!("GPKG:{}", gpkg.display())]);

    let license_xml = dir.path().join("license.xml");
    fs::write(
        &license_xml,
        r#"<?xml version="1.0"?>
<license>
  <name>ODbL</name>
  <url>https://opendatacommons.org/licenses/odbl/</url>
</license>"#,
    )
    .unwrap();

    let (_, _, success) = run(
        &repo,
        &["license", "set", "cities", license_xml.to_str().unwrap()],
    );
    assert!(success);

    // Should be stored as license.xml (not license)
    assert!(repo.join("cities/.table-dataset/meta/license.xml").exists());

    let (stdout, _, _) = run(&repo, &["license", "show", "cities"]);
    assert!(stdout.contains("ODbL"));
}

#[test]
fn test_license_nonexistent_dataset() {
    let dir = tempdir("license_nodata");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    let f = dir.path().join("l.txt");
    fs::write(&f, "MIT").unwrap();

    let (_, _, success) = run(&repo, &["license", "set", "nope", f.to_str().unwrap()]);
    assert!(!success, "should fail for nonexistent dataset");
}

#[test]
fn test_metadata_on_file_dataset() {
    let dir = tempdir("meta_file_ds");
    let repo = dir.path().join("repo");
    run(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);

    // Add a file to create the dataset
    let doc = dir.path().join("report.pdf");
    fs::write(&doc, "PDF content").unwrap();
    run(&repo, &["files", "add", doc.to_str().unwrap()]);

    // Set metadata on the file dataset
    let meta_file = dir.path().join("meta.xml");
    fs::write(&meta_file, "<dataset><name>Reports</name></dataset>").unwrap();

    let (stdout, _, success) = run(
        &repo,
        &["metadata", "set", "files", meta_file.to_str().unwrap()],
    );
    assert!(success, "metadata set on file dataset: {stdout}");

    let (stdout, _, success) = run(&repo, &["metadata", "show", "files"]);
    assert!(success);
    assert!(stdout.contains("Reports"));
}

// ─── Point Cloud Tests ───────────────────────────────────────────────────────

/// Create a minimal LAS file for testing.
fn create_test_las(path: &Path) {
    use las::header::Builder;
    use las::point::Format;
    use las::{Point, Writer};

    let mut builder = Builder::default();
    builder.point_format = Format::new(0).unwrap();
    let header = builder.into_header().unwrap();
    let mut writer = Writer::from_path(path, header).unwrap();
    let point = Point {
        x: 1.0,
        y: 2.0,
        z: 3.0,
        ..Default::default()
    };
    writer.write_point(point).unwrap();
    writer.close().unwrap();
}

#[test]
fn test_pointcloud_import_and_ls() {
    let dir = tempdir("pointcloud");
    let repo = dir.path();
    run(repo, &["init"]);
    setup_git_config(repo);

    // Create a test LAS file
    let las_file = repo.join("test-tile.las");
    create_test_las(&las_file);

    // Import point cloud
    let (stdout, stderr, success) = run(
        repo,
        &[
            "pointcloud",
            "import",
            "--dataset",
            "lidar/scan1",
            las_file.to_str().unwrap(),
        ],
    );
    assert!(success, "pointcloud import failed: {stdout}\n{stderr}");
    assert!(stdout.contains("imported tile:"));
    assert!(stdout.contains("1 tile(s)"));

    // Verify dataset structure
    let ds_dir = repo.join("lidar/scan1/.point-cloud-dataset.v1");
    assert!(ds_dir.join("meta/title").exists());
    assert!(ds_dir.join("meta/format.json").exists());
    assert!(ds_dir.join("meta/schema.json").exists());
    assert!(ds_dir.join("tile").exists());

    // Check format.json
    let format: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(ds_dir.join("meta/format.json")).unwrap())
            .unwrap();
    assert_eq!(format["compression"], "las");
    assert_eq!(format["pointDataRecordFormat"], 0);

    // List point cloud datasets
    let (stdout, _, success) = run(repo, &["pointcloud", "ls"]);
    assert!(success);
    assert!(stdout.contains("lidar/scan1"));
    assert!(stdout.contains("1 tile(s)"));

    // Should appear in data ls too
    let (stdout, _, success) = run(repo, &["data", "ls"]);
    assert!(success);
    assert!(stdout.contains("lidar/scan1 (point cloud)"));
}

#[test]
fn test_pointcloud_info() {
    let dir = tempdir("pointcloud-info");
    let repo = dir.path();
    run(repo, &["init"]);
    setup_git_config(repo);

    let las_file = repo.join("cloud.las");
    create_test_las(&las_file);

    run(
        repo,
        &[
            "pointcloud",
            "import",
            "--dataset",
            "mycloud",
            las_file.to_str().unwrap(),
        ],
    );

    let (stdout, _, success) = run(repo, &["pointcloud", "info", "mycloud"]);
    assert!(success);
    assert!(stdout.contains("Title: mycloud"));
    assert!(stdout.contains("Format:"));
    assert!(stdout.contains("Compression: las"));
    assert!(stdout.contains("Schema:"));
    assert!(stdout.contains("X: integer(32)"));
    assert!(stdout.contains("Y: integer(32)"));
    assert!(stdout.contains("Z: integer(32)"));
    assert!(stdout.contains("Tiles: 1"));
}

#[test]
fn test_pointcloud_info_nonexistent() {
    let dir = tempdir("pointcloud-noexist");
    let repo = dir.path();
    run(repo, &["init"]);

    let (_, stderr, success) = run(repo, &["pointcloud", "info", "nope"]);
    assert!(!success);
    assert!(stderr.contains("not found"));
}

// ─── Raster Tests ────────────────────────────────────────────────────────────

/// Create a minimal TIFF file for testing (2x2 grayscale).
fn create_test_tiff(path: &Path) {
    use std::io::BufWriter;
    use tiff::encoder::TiffEncoder;
    use tiff::encoder::colortype::Gray8;

    let file = std::fs::File::create(path).unwrap();
    let buf = BufWriter::new(file);
    let mut encoder = TiffEncoder::new(buf).unwrap();
    let data: [u8; 4] = [10, 20, 30, 40];
    encoder.write_image::<Gray8>(2, 2, &data).unwrap();
}

#[test]
fn test_raster_import_and_ls() {
    let dir = tempdir("raster");
    let repo = dir.path();
    run(repo, &["init"]);
    setup_git_config(repo);

    let tiff_file = repo.join("aerial.tif");
    create_test_tiff(&tiff_file);

    // Import raster
    let (stdout, stderr, success) = run(
        repo,
        &[
            "raster",
            "import",
            "--dataset",
            "aerials/north",
            tiff_file.to_str().unwrap(),
        ],
    );
    assert!(success, "raster import failed: {stdout}\n{stderr}");
    assert!(stdout.contains("imported tile:"));
    assert!(stdout.contains("1 tile(s)"));

    // Verify dataset structure
    let ds_dir = repo.join("aerials/north/.raster-dataset.v1");
    assert!(ds_dir.join("meta/title").exists());
    assert!(ds_dir.join("meta/format.json").exists());
    assert!(ds_dir.join("meta/schema.json").exists());
    assert!(ds_dir.join("tile").exists());

    // Check format.json
    let format: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(ds_dir.join("meta/format.json")).unwrap())
            .unwrap();
    assert_eq!(format["fileType"], "geotiff");

    // List raster datasets
    let (stdout, _, success) = run(repo, &["raster", "ls"]);
    assert!(success);
    assert!(stdout.contains("aerials/north"));
    assert!(stdout.contains("1 tile(s)"));

    // Should appear in data ls too
    let (stdout, _, success) = run(repo, &["data", "ls"]);
    assert!(success);
    assert!(stdout.contains("aerials/north (raster)"));
}

#[test]
fn test_raster_info() {
    let dir = tempdir("raster-info");
    let repo = dir.path();
    run(repo, &["init"]);
    setup_git_config(repo);

    let tiff_file = repo.join("dem.tif");
    create_test_tiff(&tiff_file);

    run(
        repo,
        &[
            "raster",
            "import",
            "--dataset",
            "elevation",
            tiff_file.to_str().unwrap(),
        ],
    );

    let (stdout, _, success) = run(repo, &["raster", "info", "elevation"]);
    assert!(success);
    assert!(stdout.contains("Title: elevation"));
    assert!(stdout.contains("Format:"));
    assert!(stdout.contains("File Type: geotiff"));
    assert!(stdout.contains("Schema: 1 band(s)"));
    assert!(stdout.contains("Band 1: integer(8)"));
    assert!(stdout.contains("Tiles: 1"));
}

#[test]
fn test_raster_info_nonexistent() {
    let dir = tempdir("raster-noexist");
    let repo = dir.path();
    run(repo, &["init"]);

    let (_, stderr, success) = run(repo, &["raster", "info", "nope"]);
    assert!(!success);
    assert!(stderr.contains("not found"));
}

#[test]
fn test_pointcloud_multiple_tiles() {
    let dir = tempdir("pointcloud-multi");
    let repo = dir.path();
    run(repo, &["init"]);
    setup_git_config(repo);

    let las1 = repo.join("tile-a.las");
    let las2 = repo.join("tile-b.las");
    create_test_las(&las1);
    create_test_las(&las2);

    let (stdout, _, success) = run(
        repo,
        &[
            "pointcloud",
            "import",
            "--dataset",
            "scan",
            las1.to_str().unwrap(),
            las2.to_str().unwrap(),
        ],
    );
    assert!(success);
    assert!(stdout.contains("2 tile(s)"));

    // Both tiles should be in different shard directories
    let (stdout, _, success) = run(repo, &["pointcloud", "ls"]);
    assert!(success);
    assert!(stdout.contains("2 tile(s)"));
}

// ─── Feature Storage Tests ───────────────────────────────────────────────────

#[test]
fn test_features_are_in_git_and_never_on_disk() {
    let dir = tempdir("features-off-disk");
    let repo = repo_with_cities(&dir, &[], &[]);
    assert_eq!(feature_files_on_disk(&repo), Vec::<PathBuf>::new());

    succeed(&repo, &["switch", "-c", "edits"]);
    edit_working_copy(
        &repo,
        "UPDATE cities SET population = 5 WHERE fid = 1; DELETE FROM cities WHERE fid = 2;",
    );
    succeed(&repo, &["commit", "-m", "Edit"]);
    succeed(&repo, &["switch", "master"]);
    succeed(&repo, &["merge", "edits"]);
    assert_eq!(feature_files_on_disk(&repo), Vec::<PathBuf>::new());
    assert_eq!(git(&repo, &["status", "--porcelain"]), b"");
    let merged = [(1, 5), (3, 24870895)];
    assert_eq!(committed_populations(&repo, "cities"), merged);

    let clone = dir.path().join("clone");
    succeed(
        dir.path(),
        &["clone", repo.to_str().unwrap(), clone.to_str().unwrap()],
    );
    succeed(&clone, &["checkout"]);
    assert_eq!(feature_files_on_disk(&clone), Vec::<PathBuf>::new());
    assert_eq!(git(&clone, &["status", "--porcelain"]), b"");
    assert_eq!(working_copy_population_in(&clone, "clone.gpkg", 1), Some(5));
}

fn working_copy_population_in(repo: &Path, working_copy: &str, fid: i64) -> Option<i64> {
    rusqlite::Connection::open(repo.join(working_copy))
        .unwrap()
        .query_row(
            "SELECT population FROM cities WHERE fid = ?1",
            [fid],
            |row| row.get(0),
        )
        .ok()
}

#[test]
fn test_conflicted_features_leave_the_disk_when_the_merge_ends() {
    for end_of_merge in [
        &[&["resolve", "--theirs"][..], &["merge", "--continue"]][..],
        &[&["merge", "--abort"]],
    ] {
        let dir = tempdir("conflict-files");
        let repo = repo_with_conflicted_merge(
            &dir,
            "UPDATE cities SET population = 11",
            "UPDATE cities SET population = 21",
        );
        let stderr = refused(&repo, &["checkout"]);
        assert!(stderr.contains("is in conflict"), "{stderr}");

        for args in end_of_merge {
            succeed(&repo, args);
        }

        assert_eq!(feature_files_on_disk(&repo), Vec::<PathBuf>::new());
        assert_eq!(git(&repo, &["status", "--porcelain"]), b"");
        succeed(&repo, &["checkout"]);
    }
}

#[test]
fn test_repositories_with_feature_files_on_disk_are_converted() {
    let dir = tempdir("convert");
    let repo = repo_with_cities(&dir, &[], &[]);
    git(&repo, &["sparse-checkout", "disable"]);
    let on_disk = feature_files_on_disk(&repo);
    assert_eq!(on_disk.len(), 3);
    // uncommitted imports of older versions are files that git does not track
    let cities = repo.join("cities");
    let towns = repo.join("towns");
    for path in feature_files_on_disk(&cities) {
        let copy = towns.join(path.strip_prefix(&cities).unwrap());
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::copy(&path, copy).unwrap();
    }
    for file_name in ["schema.json", "path-structure.json", "title"] {
        let meta = ".table-dataset/meta";
        fs::create_dir_all(towns.join(meta)).unwrap();
        fs::copy(
            cities.join(meta).join(file_name),
            towns.join(meta).join(file_name),
        )
        .unwrap();
    }
    fs::remove_file(&on_disk[0]).unwrap();

    let (_, stderr, success) = run(&repo, &["status"]);
    assert!(
        success && stderr.contains("Moving the feature files"),
        "{stderr}"
    );
    assert_eq!(feature_files_on_disk(&repo), Vec::<PathBuf>::new());
    assert_eq!(feature_paths(&repo, "cities").len(), 2);
    assert_eq!(feature_paths(&repo, "towns").len(), 3);

    let (_, stderr, success) = run(&repo, &["commit", "-m", "Converted"]);
    assert!(success && !stderr.contains("Moving"), "{stderr}");
    assert_eq!(committed_populations(&repo, "cities").len(), 2);
    let info = succeed(&repo, &["data", "info", "towns"]);
    assert!(info.contains("Features: 3"), "{info}");
}

#[test]
fn test_features_whose_paths_differ_only_in_case_are_all_stored() {
    let dir = tempdir("path-case");
    let repo = empty_repo(&dir);
    // keys 64 apart are in directories A to Z and then a to z
    let source = test_gpkg_changed_by(
        &dir,
        "many.gpkg",
        "DELETE FROM cities;
         WITH RECURSIVE keys(fid) AS (SELECT 1 UNION ALL SELECT fid + 1 FROM keys WHERE fid < 5000)
         INSERT INTO cities SELECT fid, 'city ' || fid, fid * 2, NULL FROM keys;",
    );
    succeed(&repo, &["import", &source]);
    succeed(&repo, &["commit", "-m", "Import"]);
    edit_working_copy(&repo, "UPDATE cities SET population = fid * 3");
    succeed(&repo, &["commit", "-m", "Edit every feature"]);

    let expected: Vec<(i64, i64)> = (1..=5000).map(|fid| (fid, fid * 3)).collect();
    assert_eq!(committed_populations(&repo, "cities"), expected);
    succeed(&repo, &["reset", "HEAD~1"]);
    assert_eq!(working_copy_population(&repo, "cities", 4999), Some(9998));
}

#[test]
fn test_restore_drops_features_added_after_the_source_commit() {
    let dir = tempdir("restore-older");
    let repo = repo_with_cities(&dir, &[], &[]);
    edit_working_copy(
        &repo,
        "INSERT INTO cities (name, population) VALUES ('Osaka', 7);
         UPDATE cities SET population = 5 WHERE fid = 1;",
    );
    succeed(&repo, &["commit", "-m", "Osaka"]);

    succeed(&repo, &["restore", "cities", "--source", "HEAD~1"]);
    assert_eq!(working_copy_population(&repo, "cities", 4), None);
    succeed(&repo, &["commit", "-m", "Restored"]);

    let original = [(1, 13960000), (2, 11034555), (3, 24870895)];
    assert_eq!(committed_populations(&repo, "cities"), original);
    let stderr = refused(&repo, &["restore", "towns"]);
    assert!(
        stderr.contains("towns is not a dataset at HEAD"),
        "{stderr}"
    );
}

#[test]
fn test_reset_discards_an_uncommitted_import_and_merge_refuses_it() {
    let dir = tempdir("uncommitted-import");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["branch", "other"]);
    let source = format!("GPKG:{}", dir.path().join("data.gpkg").display());
    succeed(&repo, &["import", &source, "--name", "towns"]);

    let stderr = refused(&repo, &["merge", "other"]);
    assert!(stderr.contains("is not committed"), "{stderr}");
    succeed(&repo, &["reset"]);

    let datasets = succeed(&repo, &["data", "ls"]);
    assert!(
        datasets.contains("cities") && !datasets.contains("towns"),
        "{datasets}"
    );
    succeed(&repo, &["merge", "other"]);
}
