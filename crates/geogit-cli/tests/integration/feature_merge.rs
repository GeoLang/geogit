use std::fs;
use std::path::{Path, PathBuf};

use geogit_encoding::value::ColumnValue;

use super::{
    TempDir, committed_populations, edit_working_copy, exported_geojson, feature_files_on_disk,
    git, gpkg_point_blob, refused, repo_with_cities, setup_git_config, stored_feature, succeed,
    tempdir, test_gpkg_changed_by, working_copy_population,
};

fn commit_edit(repo: &Path, sql: &str) {
    edit_working_copy(repo, sql);
    succeed(repo, &["commit", "-m", sql]);
}

fn git_line(repo: &Path, args: &[&str]) -> String {
    String::from_utf8(git(repo, args)).unwrap().trim().into()
}

fn repo_with_branches(dir: &TempDir, feature_edit: &str, master_edit: &str) -> PathBuf {
    let repo = repo_with_cities(dir, &[], &[]);
    succeed(&repo, &["switch", "-c", "feature"]);
    commit_edit(&repo, feature_edit);
    succeed(&repo, &["switch", "master"]);
    commit_edit(&repo, master_edit);
    repo
}

fn assert_merged(repo: &Path) {
    let parents = git_line(repo, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split(' ').count(), 2, "{parents}");
    assert_eq!(git_line(repo, &["status", "--porcelain"]), "");
    assert_eq!(feature_files_on_disk(repo), Vec::<PathBuf>::new());
    let status = succeed(repo, &["status"]);
    assert!(
        status.contains("working copy clean")
            && !status.contains("merge in progress")
            && !status.contains("out of date"),
        "{status}"
    );
}

const FEATURE_1: &str = "cities/.table-dataset/feature/A/A/A/A/kQE=";
const FEATURE_2: &str = "cities/.table-dataset/feature/A/A/A/A/kQI=";

fn point_sql(x: f64, y: f64) -> String {
    let hex: String = gpkg_point_blob(x, y)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("x'{hex}'")
}

#[test]
fn edits_to_different_attributes_of_one_feature_merge() {
    let dir = tempdir("merge-disjoint");
    let moved = format!(
        "UPDATE cities SET geom = {} WHERE fid = 1",
        point_sql(1.0, 2.0)
    );
    let repo = repo_with_branches(
        &dir,
        &format!("{moved}; UPDATE cities SET population = 5 WHERE fid IN (1, 2);"),
        "UPDATE cities SET name = 'Edo' WHERE fid = 1;
         UPDATE cities SET population = 5 WHERE fid = 2;",
    );
    let sides = [
        git_line(&repo, &["rev-parse", "master"]),
        git_line(&repo, &["rev-parse", "feature"]),
    ];

    let output = succeed(&repo, &["merge", "feature"]);

    assert!(output.contains("Merge branch 'feature'"), "{output}");
    assert_merged(&repo);
    assert_eq!(
        git_line(&repo, &["log", "-1", "--format=%P"]),
        sides.join(" ")
    );
    assert_eq!(
        committed_populations(&repo, "cities"),
        [(1, 5), (2, 5), (3, 24870895)]
    );
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(5));

    let merged_blob = git_line(&repo, &["rev-parse", &format!("HEAD:{FEATURE_1}")]);
    succeed(&repo, &["reset", "HEAD~1"]);
    commit_edit(
        &repo,
        &format!("{moved}; UPDATE cities SET population = 5, name = 'Edo' WHERE fid = 1;"),
    );
    assert_eq!(
        git_line(&repo, &["rev-parse", &format!("HEAD:{FEATURE_1}")]),
        merged_blob
    );
}

#[test]
fn inserts_and_deletes_on_different_features_merge() {
    let dir = tempdir("merge-inserts");
    let same_insert = "INSERT INTO cities (fid, name, population) VALUES (9, 'Lima', 9);";
    let repo = repo_with_branches(
        &dir,
        &format!(
            "{same_insert} INSERT INTO cities (fid, name, population) VALUES (7, 'Oslo', 7);
             DELETE FROM cities WHERE fid = 3;"
        ),
        &format!("{same_insert} UPDATE cities SET population = 5 WHERE fid = 1;"),
    );

    succeed(&repo, &["merge", "feature"]);

    assert_merged(&repo);
    let merged = [(1, 5), (2, 11034555), (7, 7), (9, 9)];
    assert_eq!(committed_populations(&repo, "cities"), merged);
    for (fid, population) in merged {
        let in_working_copy = working_copy_population(&repo, "cities", fid);
        assert_eq!(in_working_copy, Some(population));
    }
    assert_eq!(working_copy_population(&repo, "cities", 3), None);
    commit_edit(
        &repo,
        "INSERT INTO cities (name, population) VALUES ('Rome', 10)",
    );
    assert_eq!(working_copy_population(&repo, "cities", 10), Some(10));
}

#[test]
fn different_values_for_one_attribute_conflict_and_resolve_by_attribute() {
    let dir = tempdir("merge-attribute");
    let repo = repo_with_branches(
        &dir,
        &format!(
            "UPDATE cities SET population = 11, name = 'Tokio', geom = {} WHERE fid = 1",
            point_sql(1.0, 2.0)
        ),
        "UPDATE cities SET population = 21, name = 'Edo' WHERE fid = 1",
    );

    let output = succeed(&repo, &["merge", "feature"]);
    let listed = succeed(&repo, &["conflicts"]);
    for output in [&output, &listed] {
        assert!(output.contains(FEATURE_1), "{output}");
        assert!(output.contains("cities feature 1\n"), "{output}");
        assert!(
            output.contains("population: ancestor 13960000, ours 21, theirs 11\n"),
            "{output}"
        );
        assert!(
            output.contains("name: ancestor \"Tokyo\", ours \"Edo\", theirs \"Tokio\"\n"),
            "{output}"
        );
        assert!(!output.contains("geom:"), "{output}");
    }
    let status = succeed(&repo, &["status"]);
    assert!(status.contains("1 conflict(s) left"), "{status}");
    let stderr = refused(&repo, &["merge", "--continue"]);
    assert!(stderr.contains("1 conflict(s) remaining"), "{stderr}");

    let stderr = refused(&repo, &["resolve", "--attribute", "geom", "--ours"]);
    assert!(stderr.contains("attribute named geom"), "{stderr}");
    succeed(&repo, &["resolve", "--attribute", "population", "--theirs"]);
    let listed = succeed(&repo, &["conflicts"]);
    assert!(
        listed.contains("name: ") && !listed.contains("population: "),
        "{listed}"
    );
    succeed(
        &repo,
        &["resolve", FEATURE_1, "--attribute", "name", "--ours"],
    );
    succeed(&repo, &["merge", "--continue"]);

    assert_merged(&repo);
    let values = stored_feature(&repo, FEATURE_1).values;
    assert_eq!(values[0], ColumnValue::Text("Edo".into()));
    assert_eq!(values[1], ColumnValue::Integer(11));
    let mut moved = gpkg_point_blob(1.0, 2.0);
    moved[4..8].fill(0);
    assert_eq!(values[2], ColumnValue::Geometry(moved));
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(11));
}

#[test]
fn geometries_moved_on_both_sides_conflict() {
    let dir = tempdir("merge-geometry");
    let moved_to = |x| {
        format!(
            "UPDATE cities SET geom = {} WHERE fid = 2",
            point_sql(x, 2.0)
        )
    };
    let repo = repo_with_branches(&dir, &moved_to(1.0), &moved_to(3.0));

    let output = succeed(&repo, &["merge", "feature"]);

    let point = |x: &str, y: &str| format!(r#"{{"coordinates":[{x},{y}],"type":"Point"}}"#);
    let line = format!(
        "geom: ancestor {}, ours {}, theirs {}",
        point("77.209", "28.6139"),
        point("3", "2"),
        point("1", "2")
    );
    assert!(output.contains(&line), "{output}");
}

#[test]
fn lines_of_one_text_attribute_are_not_merged() {
    let dir = tempdir("merge-text-lines");
    let repo = repo_with_cities(&dir, &[], &[]);
    commit_edit(
        &repo,
        "UPDATE cities SET geom = NULL, name = 'one' || char(10) || 'a' || char(10) || 'b' || char(10) || 'two' WHERE fid = 1",
    );
    succeed(&repo, &["switch", "-c", "feature"]);
    commit_edit(
        &repo,
        "UPDATE cities SET name = replace(name, 'one', 'ONE') WHERE fid = 1",
    );
    succeed(&repo, &["switch", "master"]);
    commit_edit(
        &repo,
        "UPDATE cities SET name = replace(name, 'two', 'TWO') WHERE fid = 1",
    );

    let output = succeed(&repo, &["merge", "feature"]);

    assert!(
        output.contains(r#"ours "one\na\nb\nTWO", theirs "ONE\na\nb\ntwo""#),
        "{output}"
    );
}

#[test]
fn an_edit_and_a_delete_of_one_feature_conflict() {
    let edit = "UPDATE cities SET population = 5 WHERE fid = 2";
    // git takes this for a rename of feature 2 to feature 8
    let delete = "INSERT INTO cities SELECT 8, name, population, geom FROM cities WHERE fid = 2;
                  DELETE FROM cities WHERE fid = 2;";
    let kept = [(1, 13960000), (2, 5), (3, 24870895), (8, 11034555)];
    let deleted = [(1, 13960000), (3, 24870895), (8, 11034555)];
    for (feature_edit, master_edit, values, resolution, expected) in [
        (
            edit,
            delete,
            "ours deleted, theirs 5",
            "--theirs",
            &kept[..],
        ),
        (delete, edit, "ours 5, theirs deleted", "--theirs", &deleted),
        (delete, edit, "ours 5, theirs deleted", "--ours", &kept),
    ] {
        let dir = tempdir("merge-delete");
        let repo = repo_with_branches(&dir, feature_edit, master_edit);

        let output = succeed(&repo, &["merge", "feature"]);
        assert!(output.contains("cities feature 2\n"), "{output}");
        let line = format!("population: ancestor 11034555, {values}\n");
        assert!(output.contains(&line), "{output}");
        assert!(!output.contains("feature 8"), "{output}");

        succeed(&repo, &["resolve", resolution]);
        succeed(&repo, &["merge", "--continue"]);
        assert_merged(&repo);
        assert_eq!(committed_populations(&repo, "cities"), expected);
    }
}

#[test]
fn one_key_inserted_on_both_sides_with_different_values_conflicts() {
    let dir = tempdir("merge-same-key");
    let insert = |population| {
        format!("INSERT INTO cities (name, population) VALUES ('Osaka', {population})")
    };
    let repo = repo_with_branches(&dir, &insert(7), &insert(8));

    let output = succeed(&repo, &["merge", "feature"]);
    assert!(
        output.contains("cities feature 4\n")
            && output.contains("population: ancestor missing, ours 8, theirs 7\n")
            && !output.contains("name: "),
        "{output}"
    );

    succeed(&repo, &["resolve", "--theirs"]);
    succeed(&repo, &["merge", "--continue"]);
    assert_merged(&repo);
    assert_eq!(working_copy_population(&repo, "cities", 4), Some(7));
}

#[test]
fn conflicts_resolve_one_at_a_time_and_abort_restores_the_branch() {
    let dir = tempdir("merge-one-at-a-time");
    let repo = repo_with_branches(
        &dir,
        "UPDATE cities SET population = 11; UPDATE cities SET name = 'Lagos' WHERE fid = 3;",
        "UPDATE cities SET population = 21",
    );
    let head = git_line(&repo, &["rev-parse", "HEAD"]);

    succeed(&repo, &["merge", "feature"]);
    succeed(&repo, &["resolve", FEATURE_1, "--theirs"]);
    succeed(&repo, &["merge", "--abort"]);
    assert_eq!(git_line(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_line(&repo, &["status", "--porcelain"]), "");
    let ours = [(1, 21), (2, 21), (3, 21)];
    assert_eq!(committed_populations(&repo, "cities"), ours);
    assert_eq!(succeed(&repo, &["conflicts"]), "No conflicts.\n");

    succeed(&repo, &["merge", "feature"]);
    succeed(&repo, &["resolve", FEATURE_1, "--theirs"]);
    succeed(&repo, &["resolve", FEATURE_2, "--with", "delete"]);
    let status = succeed(&repo, &["status"]);
    assert!(status.contains("1 conflict(s) left"), "{status}");
    succeed(&repo, &["resolve", "cities", "--with", "workingcopy"]);
    succeed(&repo, &["merge", "--continue"]);
    assert_merged(&repo);
    assert_eq!(committed_populations(&repo, "cities"), [(1, 11), (3, 21)]);
    assert_eq!(working_copy_population(&repo, "cities", 2), None);
}

fn property(repo: &Path, name: &str) -> Vec<(String, serde_json::Value)> {
    let mut values: Vec<(String, serde_json::Value)> = exported_geojson(repo, "cities")
        .iter()
        .map(|feature| {
            let properties = &feature["properties"];
            let city = properties["name"].as_str().unwrap().to_string();
            (city, properties[name].clone())
        })
        .collect();
    values.sort_by(|(left, _), (right, _)| left.cmp(right));
    values
}

fn reimport(repo: &Path, dir: &TempDir, file_name: &str, sql: &str) {
    let source = test_gpkg_changed_by(dir, file_name, sql);
    succeed(repo, &["import", &source, "--replace"]);
    succeed(repo, &["commit", "-m", sql]);
}

#[test]
fn a_column_added_on_one_side_merges_with_edits_on_the_other() {
    for replaced_branch in ["feature", "master"] {
        let dir = tempdir("merge-column");
        let repo = repo_with_cities(&dir, &[], &[]);
        succeed(&repo, &["branch", "feature"]);
        let edited_branch = ["master", "feature"]
            .into_iter()
            .find(|branch| *branch != replaced_branch)
            .unwrap();
        succeed(&repo, &["switch", replaced_branch]);
        reimport(
            &repo,
            &dir,
            "height.gpkg",
            "ALTER TABLE cities ADD COLUMN height INTEGER; UPDATE cities SET height = fid * 10;",
        );
        succeed(&repo, &["switch", edited_branch]);
        commit_edit(
            &repo,
            "UPDATE cities SET population = 5 WHERE fid = 1; DELETE FROM cities WHERE fid = 3;
             INSERT INTO cities (name, population) VALUES ('Osaka', 7);",
        );
        succeed(&repo, &["switch", "master"]);

        let output = succeed(&repo, &["merge", "feature"]);
        // the import gave the deleted feature a height
        let deleted_line = if replaced_branch == "master" {
            "height: ancestor NULL, ours 30, theirs deleted\n"
        } else {
            "height: ancestor NULL, ours deleted, theirs 30\n"
        };
        assert!(output.contains(deleted_line), "{output}");
        assert_eq!(output.matches(" feature ").count(), 1, "{output}");
        succeed(&repo, &["resolve", "--with", "delete"]);
        succeed(&repo, &["merge", "--continue"]);

        assert_merged(&repo);
        assert_eq!(
            committed_populations(&repo, "cities"),
            [(1, 5), (2, 11034555), (4, 7)]
        );
        let heights = property(&repo, "height");
        assert_eq!(heights[0], ("Delhi".to_string(), 20.into()));
        assert_eq!(heights[1].0, "Osaka");
        assert_eq!(heights[1].1, serde_json::Value::Null);
        assert_eq!(heights[2], ("Tokyo".to_string(), 10.into()));
        commit_edit(&repo, "UPDATE cities SET height = 1 WHERE name = 'Osaka'");
        assert_eq!(property(&repo, "height")[1].1, 1);
    }
}

#[test]
fn columns_added_on_both_sides_merge() {
    let dir = tempdir("merge-two-columns");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["branch", "feature"]);
    for (branch, column) in [("feature", "height"), ("master", "mayor")] {
        succeed(&repo, &["switch", branch]);
        reimport(
            &repo,
            &dir,
            &format!("{column}.gpkg"),
            &format!(
                "ALTER TABLE cities ADD COLUMN {column} TEXT; UPDATE cities SET {column} = '{column} ' || fid;"
            ),
        );
    }

    succeed(&repo, &["merge", "feature"]);

    assert_merged(&repo);
    for column in ["height", "mayor"] {
        assert_eq!(
            property(&repo, column)[0],
            ("Delhi".to_string(), format!("{column} 2").into())
        );
    }
    commit_edit(
        &repo,
        "UPDATE cities SET mayor = 'Koike', height = 'low' WHERE fid = 1",
    );
}

#[test]
fn a_column_dropped_on_one_side_merges_with_edits_to_other_columns() {
    let dir = tempdir("merge-dropped-column");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["switch", "-c", "feature"]);
    commit_edit(&repo, "UPDATE cities SET name = 'Edo' WHERE fid = 1");
    succeed(&repo, &["switch", "master"]);
    reimport(
        &repo,
        &dir,
        "dropped.gpkg",
        "ALTER TABLE cities DROP COLUMN population;",
    );

    succeed(&repo, &["merge", "feature"]);

    assert_merged(&repo);
    let names: Vec<String> = property(&repo, "name")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(names, ["Delhi", "Edo", "Shanghai"]);
    assert_eq!(stored_feature(&repo, FEATURE_1).values.len(), 2);
}

#[test]
fn schema_changes_that_do_not_merge_are_refused_before_anything_changes() {
    let add_height = "ALTER TABLE cities ADD COLUMN height INTEGER;";
    let edit = "UPDATE cities SET population = 5 WHERE fid = 1";
    for (feature_import, master_import, error) in [
        (
            add_height,
            Some("ALTER TABLE cities ADD COLUMN height INTEGER; DELETE FROM cities WHERE fid = 1;"),
            "different columns with the name height",
        ),
        (
            "ALTER TABLE cities DROP COLUMN population;",
            None,
            "column population was dropped on one side, and the other side edited it in feature 1",
        ),
        (
            "INSERT INTO gpkg_spatial_ref_sys VALUES ('Web', 3857, 'EPSG', 3857, 'PROJCS[\"Web\"]', NULL);
             UPDATE gpkg_geometry_columns SET srs_id = 3857;",
            None,
            "coordinate system of column geom was changed",
        ),
    ] {
        let dir = tempdir("merge-schema-refused");
        let repo = repo_with_cities(&dir, &[], &[]);
        succeed(&repo, &["switch", "-c", "feature"]);
        reimport(&repo, &dir, "feature.gpkg", feature_import);
        succeed(&repo, &["switch", "master"]);
        match master_import {
            Some(sql) => reimport(&repo, &dir, "master.gpkg", sql),
            None => commit_edit(&repo, edit),
        }
        let head = git_line(&repo, &["rev-parse", "HEAD"]);

        let stderr = refused(&repo, &["merge", "feature"]);

        assert!(
            stderr.contains("cannot merge cities") && stderr.contains(error),
            "{stderr}"
        );
        assert_eq!(git_line(&repo, &["rev-parse", "HEAD"]), head);
        assert_eq!(git_line(&repo, &["status", "--porcelain"]), "");
        let status = succeed(&repo, &["status"]);
        assert!(!status.contains("merge in progress"), "{status}");
    }
}

#[test]
fn datasets_added_or_deleted_on_one_side_merge_or_are_refused() {
    let dir = tempdir("merge-datasets");
    let repo = repo_with_cities(&dir, &[], &[]);
    let source = format!("GPKG:{}", dir.path().join("data.gpkg").display());
    for dataset in ["towns", "ports"] {
        succeed(&repo, &["import", &source, "--name", dataset]);
    }
    succeed(&repo, &["commit", "-m", "More datasets"]);
    succeed(&repo, &["branch", "deletes-cities"]);

    succeed(&repo, &["switch", "-c", "feature"]);
    succeed(&repo, &["import", &source, "--name", "villages"]);
    git(&repo, &["rm", "-r", "-q", "--sparse", "ports"]);
    commit_edit(
        &repo,
        "UPDATE cities SET population = 11 WHERE fid = 1;
         UPDATE towns SET population = 12 WHERE fid = 1;",
    );
    succeed(&repo, &["switch", "master"]);
    commit_edit(
        &repo,
        "UPDATE cities SET name = 'Edo' WHERE fid = 1;
         UPDATE towns SET population = 22 WHERE fid IN (1, 2);",
    );

    let output = succeed(&repo, &["merge", "feature"]);
    assert!(
        output.contains("towns feature 1\n") && !output.contains("cities feature"),
        "{output}"
    );
    succeed(&repo, &["resolve", "towns", "--ours"]);
    succeed(&repo, &["merge", "--continue"]);

    assert_merged(&repo);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(11));
    assert_eq!(working_copy_population(&repo, "towns", 1), Some(22));
    assert_eq!(working_copy_population(&repo, "towns", 2), Some(22));
    assert_eq!(
        working_copy_population(&repo, "villages", 1),
        Some(13960000)
    );
    let datasets = succeed(&repo, &["data", "ls"]);
    assert!(!datasets.contains("ports"), "{datasets}");

    succeed(&repo, &["switch", "deletes-cities"]);
    git(&repo, &["rm", "-r", "-q", "--sparse", "cities"]);
    git(&repo, &["commit", "-q", "-m", "Delete cities"]);
    succeed(&repo, &["reset"]);
    let stderr = refused(&repo, &["merge", "master"]);
    assert!(
        stderr.contains("cannot merge cities") && stderr.contains("deleted on one side"),
        "{stderr}"
    );
}

fn repo_with_criss_cross(dir: &TempDir, feature_edit: &str, master_edit: &str) -> PathBuf {
    let repo = repo_with_branches(dir, feature_edit, master_edit);
    succeed(&repo, &["branch", "old-master"]);
    let merge = |branch| {
        let output = succeed(&repo, &["merge", branch]);
        if output.contains("Conflicts:") {
            succeed(&repo, &["resolve", "--ours"]);
            succeed(&repo, &["merge", "--continue"]);
        }
    };
    git(&repo, &["branch", "old-feature", "feature"]);
    merge("old-feature");
    succeed(&repo, &["switch", "feature"]);
    merge("old-master");
    succeed(&repo, &["switch", "master"]);
    let bases = git_line(&repo, &["merge-base", "--all", "master", "feature"]);
    assert_eq!(bases.lines().count(), 2, "{bases}");
    repo
}

#[test]
fn criss_cross_histories_merge_against_their_merged_ancestors() {
    let dir = tempdir("merge-criss-cross");
    let repo = repo_with_criss_cross(
        &dir,
        "UPDATE cities SET name = 'Edo' WHERE fid = 1",
        "UPDATE cities SET population = 100 WHERE fid = 1",
    );
    succeed(&repo, &["switch", "feature"]);
    commit_edit(&repo, "UPDATE cities SET name = 'Tokio' WHERE fid = 1");
    succeed(&repo, &["switch", "master"]);
    commit_edit(&repo, "UPDATE cities SET population = 200 WHERE fid = 1");

    let output = succeed(&repo, &["merge", "feature"]);

    assert!(!output.contains("Conflicts:"), "{output}");
    assert_merged(&repo);
    let values = stored_feature(&repo, FEATURE_1).values;
    assert_eq!(values[0], ColumnValue::Text("Tokio".into()));
    assert_eq!(values[1], ColumnValue::Integer(200));
}

#[test]
fn criss_cross_ancestors_in_conflict_fall_back_to_the_older_value() {
    let dir = tempdir("merge-criss-cross-conflict");
    let repo = repo_with_criss_cross(
        &dir,
        "UPDATE cities SET population = 11 WHERE fid = 1",
        "UPDATE cities SET population = 21 WHERE fid = 1",
    );

    let output = succeed(&repo, &["merge", "feature"]);

    assert!(
        output.contains("population: ancestor 13960000, ours 21, theirs 11\n"),
        "{output}"
    );
}

#[test]
fn unrelated_and_merged_histories_are_reported() {
    let dir = tempdir("merge-unrelated");
    let repo = repo_with_cities(&dir, &[], &[]);
    succeed(&repo, &["branch", "old"]);
    commit_edit(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");
    let output = succeed(&repo, &["merge", "old"]);
    assert!(output.contains("Already up to date"), "{output}");

    let tree = git_line(&repo, &["rev-parse", "HEAD^{tree}"]);
    let root = git_line(&repo, &["commit-tree", "-m", "Unrelated", &tree]);
    git(&repo, &["branch", "unrelated", &root]);
    let stderr = refused(&repo, &["merge", "unrelated"]);
    assert!(stderr.contains("no commit in common"), "{stderr}");
    let stderr = refused(&repo, &["merge", "nowhere"]);
    assert!(stderr.contains("nowhere is not a branch"), "{stderr}");
}

#[test]
fn pull_merges_features() {
    let dir = tempdir("pull-merge");
    let repo = repo_with_cities(&dir, &[], &[]);
    let clone_dir = dir.path().join("clone").join("repo");
    succeed(
        dir.path(),
        &["clone", repo.to_str().unwrap(), clone_dir.to_str().unwrap()],
    );
    setup_git_config(&clone_dir);
    succeed(&clone_dir, &["checkout"]);
    commit_edit(&clone_dir, "UPDATE cities SET name = 'Edo' WHERE fid = 1");
    commit_edit(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");

    let output = succeed(&clone_dir, &["pull"]);

    assert!(output.contains("Merge branch 'master' of"), "{output}");
    assert_merged(&clone_dir);
    assert_eq!(working_copy_population(&clone_dir, "cities", 1), Some(5));
    let values = stored_feature(&clone_dir, FEATURE_1).values;
    assert_eq!(values[0], ColumnValue::Text("Edo".into()));
    let output = succeed(&clone_dir, &["pull", "origin", "master"]);
    assert!(output.contains("Already up to date"), "{output}");
}

#[test]
fn merging_100000_features_reads_only_the_changed_ones() {
    let dir = tempdir("merge-100000");
    let repo = dir.path().join("repo");
    succeed(dir.path(), &["init", repo.to_str().unwrap()]);
    setup_git_config(&repo);
    let source = test_gpkg_changed_by(
        &dir,
        "many.gpkg",
        "DELETE FROM cities;
         WITH RECURSIVE keys(fid) AS (SELECT 1 UNION ALL SELECT fid + 1 FROM keys WHERE fid < 100000)
         INSERT INTO cities SELECT fid, 'city ' || fid, fid, NULL FROM keys;",
    );
    succeed(&repo, &["import", &source]);
    succeed(&repo, &["commit", "-m", "Import"]);
    succeed(&repo, &["switch", "-c", "feature"]);
    commit_edit(&repo, "UPDATE cities SET population = 0 WHERE fid <= 5000");
    succeed(&repo, &["switch", "master"]);
    commit_edit(
        &repo,
        "UPDATE cities SET name = 'renamed' WHERE fid <= 6000",
    );

    // git cat-file prints the replacement, while trees keep the hash of the replaced blob
    let unchanged = "cities/.table-dataset/feature/A/A/M/N/kc3DUA==";
    let unchanged_blob = git_line(&repo, &["rev-parse", &format!("HEAD:{unchanged}")]);
    fs::write(dir.path().join("garbage"), "not a feature").unwrap();
    let garbage_path = dir.path().join("garbage");
    let garbage = git_line(
        &repo,
        &["hash-object", "-w", garbage_path.to_str().unwrap()],
    );
    git(&repo, &["replace", &unchanged_blob, &garbage]);
    refused(&repo, &["export", "cities", "unreadable.csv"]);

    succeed(&repo, &["merge", "feature"]);

    git(&repo, &["replace", "--delete", &unchanged_blob]);
    assert_merged(&repo);
    let populations = committed_populations(&repo, "cities");
    assert_eq!(populations.len(), 100_000);
    assert!(
        populations
            .iter()
            .all(|(fid, population)| *population == if *fid <= 5000 { 0 } else { *fid })
    );
    let working_copy = rusqlite::Connection::open(repo.join("repo.gpkg")).unwrap();
    let merged_rows: i64 = working_copy
        .query_row(
            "SELECT count(*) FROM cities
             WHERE name = CASE WHEN fid <= 6000 THEN 'renamed' ELSE 'city ' || fid END
             AND population = CASE WHEN fid <= 5000 THEN 0 ELSE fid END",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(merged_rows, 100_000);
}

#[test]
fn a_merge_applies_the_spatial_filter_to_the_working_copy() {
    let dir = tempdir("merge-spatial-filter");
    let repo = repo_with_cities(&dir, &["--spatial-filter", "70,20,145,40"], &[]);
    succeed(&repo, &["switch", "-c", "feature"]);
    commit_edit(
        &repo,
        &format!(
            "UPDATE cities SET geom = {} WHERE fid = 1",
            point_sql(1.0, 2.0)
        ),
    );
    succeed(&repo, &["switch", "master"]);
    commit_edit(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");

    succeed(&repo, &["merge", "feature"]);

    assert_merged(&repo);
    assert_eq!(working_copy_population(&repo, "cities", 1), None);
    assert_eq!(working_copy_population(&repo, "cities", 2), Some(11034555));
    assert_eq!(committed_populations(&repo, "cities")[0], (1, 5));
}

#[test]
fn a_merge_updates_a_working_copy_with_a_spatial_index() {
    let dir = tempdir("merge-spatial-index");
    let repo = repo_with_branches(
        &dir,
        "UPDATE cities SET population = 5 WHERE fid = 1",
        "UPDATE cities SET name = 'Edo' WHERE fid = 1",
    );
    edit_working_copy(
        &repo,
        "CREATE TRIGGER rtree_cities_geom_insert AFTER INSERT ON cities
         BEGIN SELECT ST_MinX(NEW.geom); END;",
    );

    succeed(&repo, &["merge", "feature"]);

    assert_merged(&repo);
    assert_eq!(working_copy_population(&repo, "cities", 1), Some(5));
}

#[test]
fn a_merge_over_an_edited_file_is_refused() {
    let dir = tempdir("merge-edited-file");
    let repo = repo_with_cities(&dir, &[], &[]);
    let title = repo.join("cities/.table-dataset/meta/title");
    succeed(&repo, &["switch", "-c", "feature"]);
    fs::write(&title, "Towns").unwrap();
    succeed(&repo, &["commit", "-m", "Title"]);
    succeed(&repo, &["switch", "master"]);
    commit_edit(&repo, "UPDATE cities SET population = 5 WHERE fid = 1");
    fs::write(&title, "Not committed").unwrap();

    let stderr = refused(&repo, &["merge", "feature"]);

    assert!(stderr.contains("merge failed"), "{stderr}");
    assert_eq!(fs::read_to_string(&title).unwrap(), "Not committed");
    assert_eq!(git(&repo, &["diff", "--cached", "--name-only"]), b"");
    let status = succeed(&repo, &["status"]);
    assert!(!status.contains("merge in progress"), "{status}");
}

#[test]
fn resolving_with_one_side_keeps_the_other_edits_of_both_sides() {
    for (side, name) in [("--ours", "Edo"), ("--theirs", "Tokio")] {
        let dir = tempdir("resolve-side");
        let repo = repo_with_branches(
            &dir,
            "UPDATE cities SET name = 'Tokio', population = 11 WHERE fid = 1",
            &format!(
                "UPDATE cities SET name = 'Edo', geom = {} WHERE fid = 1",
                point_sql(1.0, 2.0)
            ),
        );
        succeed(&repo, &["merge", "feature"]);

        succeed(&repo, &["resolve", side]);
        succeed(&repo, &["merge", "--continue"]);

        assert_merged(&repo);
        let mut moved = gpkg_point_blob(1.0, 2.0);
        moved[4..8].fill(0);
        assert_eq!(
            stored_feature(&repo, FEATURE_1).values,
            [
                ColumnValue::Text(name.into()),
                ColumnValue::Integer(11),
                ColumnValue::Geometry(moved),
            ]
        );
    }
}
