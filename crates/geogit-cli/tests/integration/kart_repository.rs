use std::fs;
use std::path::{Path, PathBuf};

use super::{TempDir, exported_geojson, git, setup_git_config, succeed, tempdir};

// koordinates/kart tests/data/points.tgz, repo commit 1582725, dataset nz_pa_points_topo_150k
const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../geogit-encoding/tests/fixtures"
);
const LEGEND: &str = "5836ddaa0c9e5dd4438f730f30d4eb45d7dc615e";

fn kart_repository(dir: &TempDir, files: &[(&str, &str)]) -> PathBuf {
    let kart = dir.path().join("kart");
    fs::create_dir(&kart).unwrap();
    git(&kart, &["init", "--quiet", "--initial-branch=main"]);
    setup_git_config(&kart);
    let dataset = "points/.table-dataset";
    let legend = format!("meta/legend/{LEGEND}");
    let meta = [
        ("meta/title", "kart_points_dataset/title"),
        ("meta/schema.json", "kart_points_dataset/schema.json"),
        (
            "meta/crs/EPSG:4326.wkt",
            "kart_points_dataset/EPSG_4326.wkt",
        ),
        (&legend, "kart_points_dataset/legend.msgpack"),
    ];
    for (path, fixture) in meta.iter().chain(files) {
        let fixture = Path::new(FIXTURES).join(fixture);
        let blob = git(&kart, &["hash-object", "-w", fixture.to_str().unwrap()]);
        let blob = String::from_utf8(blob).unwrap();
        let entry = format!("100644,{},{dataset}/{path}", blob.trim());
        git(&kart, &["update-index", "--add", "--cacheinfo", &entry]);
    }
    git(&kart, &["commit", "--quiet", "-m", "Import from kart"]);

    let repo = dir.path().join("repo");
    succeed(
        dir.path(),
        &["clone", kart.to_str().unwrap(), repo.to_str().unwrap()],
    );
    setup_git_config(&repo);
    succeed(&repo, &["checkout"]);
    repo
}

fn edit(repo: &Path, sql: &str) {
    rusqlite::Connection::open(repo.join("repo.gpkg"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    succeed(repo, &["commit", "-m", sql]);
}

fn changed_paths(repo: &Path) -> String {
    let paths = git(repo, &["diff", "--name-status", "HEAD~1", "HEAD"]);
    String::from_utf8(paths).unwrap()
}

#[test]
fn a_kart_repository_is_read_edited_and_merged() {
    let dir = tempdir("kart-repository");
    let repo = kart_repository(
        &dir,
        &[
            (
                "meta/path-structure.json",
                "kart_points_dataset/path-structure.json",
            ),
            ("feature/A/A/A/A/kQ0=", "kart_point_feature.msgpack"),
            (
                "feature/A/A/A/A/kQ4=",
                "kart_points_dataset/feature_14.msgpack",
            ),
        ],
    );
    let features = exported_geojson(&repo, "points");
    assert_eq!(features.len(), 2);
    let feature = features
        .iter()
        .find(|feature| feature["properties"]["fid"] == 13)
        .unwrap();
    assert_eq!(feature["properties"]["t50_fid"], 2_426_283);
    assert_eq!(feature["properties"]["macronated"], "N");
    assert_eq!(feature["geometry"]["type"], "Point");

    succeed(&repo, &["switch", "-c", "feature"]);
    edit(&repo, "UPDATE points SET name = 'Te Pa' WHERE fid = 13");
    let changed = "M\tpoints/.table-dataset/feature/A/A/A/A/kQ0=\n";
    assert_eq!(changed_paths(&repo), changed);
    let data = git(
        &repo,
        &["show", "HEAD:points/.table-dataset/feature/A/A/A/A/kQ0="],
    );
    let stored = geogit_encoding::feature::StoredFeature::from_msgpack(&data).unwrap();
    assert_eq!(stored.legend_hash, LEGEND);

    succeed(&repo, &["switch", "main"]);
    edit(&repo, "UPDATE points SET macronated = 'Y' WHERE fid = 13");
    succeed(&repo, &["merge", "feature"]);
    assert_eq!(changed_paths(&repo), changed);
    let merged = exported_geojson(&repo, "points")
        .into_iter()
        .find(|feature| feature["properties"]["fid"] == 13)
        .unwrap();
    assert_eq!(merged["properties"]["name"], "Te Pa");
    assert_eq!(merged["properties"]["macronated"], "Y");
}

#[test]
fn edits_to_a_kart_dataset_without_a_path_structure_keep_its_legacy_paths() {
    let dir = tempdir("kart-legacy-paths");
    let repo = kart_repository(
        &dir,
        &[("feature/2c/87/kQ0=", "kart_point_feature.msgpack")],
    );

    edit(&repo, "UPDATE points SET name = 'Te Pa' WHERE fid = 13");

    assert_eq!(
        changed_paths(&repo),
        "M\tpoints/.table-dataset/feature/2c/87/kQ0=\n"
    );
}
