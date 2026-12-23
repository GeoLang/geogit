use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use geogit_core::merge::{
    ColumnValues, FeatureMerge, FeatureVersions, MergedValue, edited_columns, merge_feature,
    merge_schemas,
};
use geogit_encoding::feature::StoredFeature;
use geogit_encoding::geometry::{geometry_value_to_geojson, gpkg_geometry_bounds};
use geogit_encoding::legend::Legend;
use geogit_encoding::schema::Schema;
use geogit_encoding::value::ColumnValue;
use geogit_git::{ChangedFile, ConflictVersion, FEATURE_DIR, Repository, UnmergedFile};
use uuid::Uuid;

use crate::{
    LEGEND_DIR, PATH_STRUCTURE_FILE, SCHEMA_FILE, feature_key, format_pk, format_value,
    load_dataset_meta, load_legends, load_legends_at,
};

pub enum MergeOutcome {
    UpToDate,
    Merged(String),
    Conflicts,
}

pub fn merge_into_head(repo: &Repository, theirs: &str, description: &str) -> Result<MergeOutcome> {
    let theirs = repo.resolve_commit(theirs)?;
    let Some(ours) = repo.head_commit()? else {
        return Ok(MergeOutcome::Merged(repo.fast_forward(&theirs)?));
    };
    let common_ancestors = repo.merge_bases(&ours, &theirs)?;
    if common_ancestors.is_empty() {
        bail!("{description} has no commit in common with the current branch");
    }
    if common_ancestors == [theirs.as_str()] {
        return Ok(MergeOutcome::UpToDate);
    }
    if common_ancestors == [ours.as_str()] {
        return Ok(MergeOutcome::Merged(repo.fast_forward(&theirs)?));
    }

    let ancestor = merge_common_ancestors(repo, &common_ancestors)?;
    let merged_files = merge_datasets(repo, &ancestor, &ours, &theirs)?;

    // git takes the merged file because only the other side differs from the ancestor
    let mut ancestor_files = Vec::new();
    let mut theirs_files = Vec::new();
    let mut resolved = Vec::new();
    let mut conflicts = Vec::new();
    for (path, file) in merged_files {
        ancestor_files.push((path.clone(), file.versions.ours.clone()));
        if file.is_in_conflict {
            theirs_files.push((path.clone(), file.versions.ours.clone()));
            conflicts.push((path, file.versions));
        } else {
            resolved.push((path, file.content));
        }
    }
    theirs_files.extend(store_files(repo, resolved)?);
    let ancestor_tree = repo.tree_with_files(&ancestor, &ancestor_files)?;
    let theirs_tree = repo.tree_with_files(&theirs, &theirs_files)?;
    repo.merge_tree_into_worktree(&ancestor_tree, &theirs_tree, description)?;
    repo.stage_unmerged(&conflicts)?;
    repo.start_merge(&theirs, &format!("Merge {description}"))?;

    if repo.list_conflicts()?.is_empty() {
        Ok(MergeOutcome::Merged(repo.commit_merge()?))
    } else {
        Ok(MergeOutcome::Conflicts)
    }
}

fn merge_common_ancestors(repo: &Repository, commits: &[String]) -> Result<String> {
    let Some((first, others)) = commits.split_first() else {
        return repo.empty_tree();
    };
    let mut merged = first.clone();
    for next in others {
        let ancestor = merge_common_ancestors(repo, &repo.merge_bases(&merged, next)?)?;
        let merged_files = merge_datasets(repo, &ancestor, &merged, next)
            .with_context(|| format!("the common ancestors {merged} and {next} do not merge"))?;
        let contents = merged_files
            .into_iter()
            .map(|(path, file)| (path, file.content));
        let files = store_files(repo, contents)?;
        let tree = repo.merge_trees_keeping_ancestor(&ancestor, &merged, next, &files)?;
        merged = repo.commit_virtual_ancestor(&tree, [&merged, next])?;
    }
    Ok(merged)
}

enum FileContent {
    Stored(String),
    New(Vec<u8>),
}

struct MergedFile {
    versions: UnmergedFile,
    // attributes in conflict have the ancestor's value here
    content: Option<FileContent>,
    is_in_conflict: bool,
}

fn store_files(
    repo: &Repository,
    files: impl IntoIterator<Item = (String, Option<FileContent>)>,
) -> Result<Vec<(String, Option<String>)>> {
    let mut stored = Vec::new();
    let mut new_paths = Vec::new();
    let mut new_contents = Vec::new();
    for (path, content) in files {
        match content {
            None => stored.push((path, None)),
            Some(FileContent::Stored(blob)) => stored.push((path, Some(blob))),
            Some(FileContent::New(content)) => {
                new_paths.push(path);
                new_contents.push(content);
            }
        }
    }
    let blobs = repo.write_blobs(&new_contents)?;
    stored.extend(new_paths.into_iter().zip(blobs.into_iter().map(Some)));
    Ok(stored)
}

struct Side<'a> {
    commit: &'a str,
    changes: HashMap<String, ChangedFile>,
}

impl Side<'_> {
    fn changed_datasets(&self) -> BTreeSet<&str> {
        self.changes
            .keys()
            .filter_map(|path| path.split_once("/.table-dataset/"))
            .map(|(dataset, _)| dataset)
            .collect()
    }
}

fn merge_datasets(
    repo: &Repository,
    ancestor: &str,
    ours: &str,
    theirs: &str,
) -> Result<BTreeMap<String, MergedFile>> {
    let side = |commit| -> Result<Side> {
        Ok(Side {
            commit,
            changes: repo.changed_files(ancestor, commit)?,
        })
    };
    let ours = side(ours)?;
    let theirs = side(theirs)?;
    let mut merged_files = BTreeMap::new();
    for dataset in ours
        .changed_datasets()
        .intersection(&theirs.changed_datasets())
    {
        merge_dataset(repo, dataset, ancestor, [&ours, &theirs], &mut merged_files)
            .with_context(|| format!("cannot merge {dataset}"))?;
    }
    Ok(merged_files)
}

fn merge_dataset(
    repo: &Repository,
    dataset: &str,
    ancestor: &str,
    [ours, theirs]: [&Side; 2],
    merged_files: &mut BTreeMap<String, MergedFile>,
) -> Result<()> {
    let schema_path = format!("{dataset}/{SCHEMA_FILE}");
    let ancestor_schema = repo.read_file_at(ancestor, &schema_path)?;
    let (ours_schema, theirs_schema) = match (
        repo.read_file_at(ours.commit, &schema_path)?,
        repo.read_file_at(theirs.commit, &schema_path)?,
    ) {
        (Some(ours), Some(theirs)) => (ours, theirs),
        (None, None) => return Ok(()),
        _ => bail!("the dataset was deleted on one side and changed on the other"),
    };
    if ancestor_schema.is_none() && ours_schema != theirs_schema {
        bail!("both sides added a dataset with this name");
    }
    let path_structure = format!("{dataset}/{PATH_STRUCTURE_FILE}");
    if repo.read_file_at(ours.commit, &path_structure)?
        != repo.read_file_at(theirs.commit, &path_structure)?
    {
        bail!("the two sides store features under different paths");
    }

    let parse = |json: &[u8]| -> Result<Schema> {
        serde_json::from_slice(json).with_context(|| format!("failed to parse {schema_path}"))
    };
    let ancestor_columns = parse(ancestor_schema.as_ref().unwrap_or(&ours_schema))?;
    let schema = merge_schemas(
        &ancestor_columns,
        &parse(&ours_schema)?,
        &parse(&theirs_schema)?,
    )?;

    let legend_dir = format!("{dataset}/{LEGEND_DIR}");
    let mut legends = HashMap::new();
    for commit in [ancestor, ours.commit, theirs.commit] {
        legends.extend(load_legends_at(repo, commit, &legend_dir)?);
    }
    let dataset_merge = DatasetMerge::new(schema, legends);
    let mut add_meta_file = |path: String, content: FileContent| {
        let file = MergedFile {
            versions: file_versions(&path, [ours, theirs]),
            content: Some(content),
            is_in_conflict: false,
        };
        merged_files.insert(path, file);
    };

    if ours_schema != theirs_schema
        && [&ours_schema, &theirs_schema]
            .iter()
            .all(|schema| Some(*schema) != ancestor_schema.as_ref())
    {
        let json = serde_json::to_string_pretty(&dataset_merge.schema)?;
        add_meta_file(schema_path, FileContent::New(json.into_bytes()));
    }
    if !dataset_merge
        .legends
        .contains_key(&dataset_merge.legend_hash)
    {
        let legend = dataset_merge.schema.legend().to_msgpack();
        let path = format!("{legend_dir}/{}", dataset_merge.legend_hash);
        add_meta_file(path, FileContent::New(legend));
    }
    // an import that replaces a dataset removes legends that features of the other side need
    for (path, change) in ours.changes.iter().chain(&theirs.changes) {
        if path.starts_with(&format!("{legend_dir}/"))
            && change.new.is_none()
            && let Some(legend) = &change.old
        {
            add_meta_file(path.clone(), FileContent::Stored(legend.clone()));
        }
    }

    let feature_dir = format!("{dataset}/{FEATURE_DIR}/");
    let dropped_columns: Vec<Uuid> = ancestor_columns
        .value_columns()
        .iter()
        .filter(|column| dataset_merge.schema.column_by_id(&column.id).is_none())
        .map(|column| column.id)
        .collect();
    if !dropped_columns.is_empty() {
        for side in [ours, theirs] {
            let edited = side.changes.iter().filter(|(path, change)| {
                path.starts_with(&feature_dir) && change.old.is_some() && change.new.is_some()
            });
            let edited: Vec<(String, UnmergedFile)> = edited
                .map(|(path, change)| {
                    let versions = UnmergedFile {
                        ancestor: change.old.clone(),
                        ours: change.new.clone(),
                        theirs: None,
                    };
                    (path.clone(), versions)
                })
                .collect();
            dataset_merge.refuse_edits_to(repo, &dropped_columns, &ancestor_columns, &edited)?;
        }
    }

    let changed_twice: Vec<(String, UnmergedFile)> = ours
        .changes
        .iter()
        .filter(|(path, _)| path.starts_with(&feature_dir))
        .filter(|(path, change)| {
            let theirs = theirs.changes.get(*path);
            theirs.is_some_and(|theirs| theirs.new != change.new)
        })
        .map(|(path, _)| (path.clone(), file_versions(path, [ours, theirs])))
        .collect();
    for batch in changed_twice.chunks(FEATURES_IN_MEMORY) {
        let features = dataset_merge.read_features(repo, batch)?;
        for ((path, versions), feature) in batch.iter().zip(features) {
            let merge = merge_feature(&dataset_merge.columns, &feature);
            let is_in_conflict = match &merge {
                FeatureMerge::Deleted => false,
                FeatureMerge::EditedAndDeleted => true,
                FeatureMerge::Values(values) => has_conflict(values),
            };
            let content = match merge {
                FeatureMerge::Deleted => None,
                FeatureMerge::EditedAndDeleted => {
                    versions.ancestor.clone().map(FileContent::Stored)
                }
                FeatureMerge::Values(_) if is_in_conflict && feature.ancestor.is_none() => None,
                FeatureMerge::Values(values) => {
                    let values = pick_values(values, ConflictVersion::Ancestor);
                    Some(FileContent::New(dataset_merge.encode(values)))
                }
            };
            let file = MergedFile {
                versions: versions.clone(),
                content,
                is_in_conflict,
            };
            merged_files.insert(path.clone(), file);
        }
    }
    Ok(())
}

const FEATURES_IN_MEMORY: usize = 10_000;

fn file_versions(path: &str, [ours, theirs]: [&Side; 2]) -> UnmergedFile {
    let (ours, theirs) = (ours.changes.get(path), theirs.changes.get(path));
    let ancestor = ours.or(theirs).and_then(|change| change.old.clone());
    let version = |side: Option<&ChangedFile>| match side {
        Some(change) => change.new.clone(),
        None => ancestor.clone(),
    };
    UnmergedFile {
        ours: version(ours),
        theirs: version(theirs),
        ancestor,
    }
}

fn has_conflict(values: &[MergedValue]) -> bool {
    values
        .iter()
        .any(|value| matches!(value, MergedValue::Conflict { .. }))
}

fn pick_values(values: Vec<MergedValue>, version: ConflictVersion) -> Vec<ColumnValue> {
    values
        .into_iter()
        .map(|value| pick_value(value, version))
        .collect()
}

fn pick_value(value: MergedValue, version: ConflictVersion) -> ColumnValue {
    match (value, version) {
        (MergedValue::Agreed(value), _) => value,
        (MergedValue::Conflict { ours, .. }, ConflictVersion::Ours) => ours,
        (MergedValue::Conflict { theirs, .. }, ConflictVersion::Theirs) => theirs,
        (MergedValue::Conflict { ancestor, .. }, ConflictVersion::Ancestor) => {
            ancestor.unwrap_or(ColumnValue::Null)
        }
    }
}

struct DatasetMerge {
    schema: Schema,
    columns: Vec<Uuid>,
    legend_hash: String,
    legends: HashMap<String, Legend>,
}

impl DatasetMerge {
    fn new(schema: Schema, legends: HashMap<String, Legend>) -> Self {
        let legend = schema.legend();
        Self {
            legend_hash: legend.hash(),
            columns: legend.value_columns,
            schema,
            legends,
        }
    }

    fn in_worktree(root: &Path, dataset: &str) -> Result<Self> {
        Ok(Self::new(
            load_dataset_meta(root, dataset)?.schema,
            load_legends(&root.join(dataset).join(LEGEND_DIR))?,
        ))
    }

    fn encode(&self, values: Vec<ColumnValue>) -> Vec<u8> {
        StoredFeature {
            legend_hash: self.legend_hash.clone(),
            values,
        }
        .to_msgpack()
    }

    fn decode(&self, path: &str, data: &[u8]) -> Result<ColumnValues> {
        let feature = StoredFeature::from_msgpack(data).with_context(|| path.to_string())?;
        let legend = self
            .legends
            .get(&feature.legend_hash)
            .with_context(|| format!("{path} has no legend {}", feature.legend_hash))?;
        Ok(legend
            .value_columns
            .iter()
            .copied()
            .zip(feature.values)
            .collect())
    }

    fn read_features(
        &self,
        repo: &Repository,
        files: &[(String, UnmergedFile)],
    ) -> Result<Vec<FeatureVersions>> {
        let blobs: Vec<String> = files
            .iter()
            .flat_map(|(_, file)| [&file.ancestor, &file.ours, &file.theirs])
            .flatten()
            .cloned()
            .collect();
        let mut contents = repo.read_objects(&blobs)?.into_iter();
        let mut read = |path: &str, blob: &Option<String>| -> Result<Option<ColumnValues>> {
            if blob.is_none() {
                return Ok(None);
            }
            let data = contents.next().flatten();
            let data = data.with_context(|| format!("git has no version of {path}"))?;
            Ok(Some(self.decode(path, &data)?))
        };
        files
            .iter()
            .map(|(path, file)| {
                Ok(FeatureVersions {
                    ancestor: read(path, &file.ancestor)?,
                    ours: read(path, &file.ours)?,
                    theirs: read(path, &file.theirs)?,
                })
            })
            .collect()
    }

    fn refuse_edits_to(
        &self,
        repo: &Repository,
        dropped_columns: &[Uuid],
        ancestor_schema: &Schema,
        edited: &[(String, UnmergedFile)],
    ) -> Result<()> {
        for batch in edited.chunks(FEATURES_IN_MEMORY) {
            for ((path, _), feature) in batch.iter().zip(self.read_features(repo, batch)?) {
                let Some(values) = &feature.ours else {
                    continue;
                };
                let edited = edited_columns(dropped_columns, feature.ancestor.as_ref(), values);
                let kept = edited.iter().find(|column| values.contains_key(*column));
                if let Some(column) = kept.and_then(|column| ancestor_schema.column_by_id(column)) {
                    bail!(
                        "column {} was dropped on one side, and the other side edited it in feature {}",
                        column.name,
                        feature_name(path)?
                    );
                }
            }
        }
        Ok(())
    }
}

fn feature_name(path: &str) -> Result<String> {
    Ok(format_pk(&feature_key(
        path.rsplit('/').next().unwrap_or(path),
    )?))
}

type FeaturesByDataset = BTreeMap<String, Vec<(String, UnmergedFile)>>;

fn unmerged_features(repo: &Repository) -> Result<FeaturesByDataset> {
    let mut features = FeaturesByDataset::new();
    for (path, file) in repo.unmerged_files()? {
        if let Some((dataset, _)) = path.split_once(&format!("/{FEATURE_DIR}/")) {
            let files = features.entry(dataset.to_string()).or_default();
            files.push((path, file));
        }
    }
    Ok(features)
}

pub fn describe_conflicts(root: &Path, repo: &Repository) -> Result<Vec<String>> {
    let features = unmerged_features(repo)?;
    let mut lines = repo.list_conflicts()?;
    lines.retain(|path| !path.contains(&format!("/{FEATURE_DIR}/")));
    for (dataset, files) in features {
        let dataset_merge = DatasetMerge::in_worktree(root, &dataset)?;
        for batch in files.chunks(FEATURES_IN_MEMORY) {
            let versions = dataset_merge.read_features(repo, batch)?;
            for ((path, _), feature) in batch.iter().zip(&versions) {
                lines.push(path.clone());
                lines.push(format!("  {dataset} feature {}", feature_name(path)?));
                lines.extend(describe_feature(&dataset_merge, feature));
            }
        }
    }
    Ok(lines)
}

fn describe_feature(dataset_merge: &DatasetMerge, feature: &FeatureVersions) -> Vec<String> {
    let columns = &dataset_merge.columns;
    let in_conflict: Vec<Uuid> = match merge_feature(columns, feature) {
        FeatureMerge::Deleted => Vec::new(),
        FeatureMerge::EditedAndDeleted => {
            let sides = [&feature.ours, &feature.theirs];
            sides
                .into_iter()
                .flatten()
                .flat_map(|kept| edited_columns(columns, feature.ancestor.as_ref(), kept))
                .collect()
        }
        FeatureMerge::Values(values) => columns
            .iter()
            .zip(values)
            .filter(|(_, value)| matches!(value, MergedValue::Conflict { .. }))
            .map(|(column, _)| *column)
            .collect(),
    };
    let value_in = |version: &Option<ColumnValues>, column: &Uuid, absent: &str| match version {
        Some(values) => describe_value(values.get(column).unwrap_or(&ColumnValue::Null)),
        None => absent.to_string(),
    };
    dataset_merge
        .schema
        .0
        .iter()
        .filter(|column| in_conflict.contains(&column.id))
        .map(|column| {
            format!(
                "    {}: ancestor {}, ours {}, theirs {}",
                column.name,
                value_in(&feature.ancestor, &column.id, "missing"),
                value_in(&feature.ours, &column.id, "deleted"),
                value_in(&feature.theirs, &column.id, "deleted"),
            )
        })
        .collect()
}

fn describe_value(value: &ColumnValue) -> String {
    const LONGEST_GEOMETRY: usize = 200;
    match value {
        ColumnValue::Text(text) => format!("{text:?}"),
        ColumnValue::Geometry(data) => {
            let geojson = geometry_value_to_geojson(value);
            let text = geojson.to_string();
            if text.len() <= LONGEST_GEOMETRY {
                return text;
            }
            let bounds = match gpkg_geometry_bounds(data) {
                Ok(bounds) => format!(
                    " in {},{},{},{}",
                    bounds.min_x, bounds.min_y, bounds.max_x, bounds.max_y
                ),
                Err(_) => String::new(),
            };
            let geometry_type = geojson["type"].as_str().unwrap_or("geometry");
            format!("{geometry_type} of {} bytes{bounds}", data.len())
        }
        other => format_value(other),
    }
}

pub fn resolve_features(
    root: &Path,
    repo: &Repository,
    conflicts: &HashSet<String>,
    side: ConflictVersion,
) -> Result<()> {
    let mut resolved = Vec::new();
    for (dataset, mut files) in unmerged_features(repo)? {
        files.retain(|(path, _)| conflicts.contains(path));
        let dataset_merge = DatasetMerge::in_worktree(root, &dataset)?;
        for batch in files.chunks(FEATURES_IN_MEMORY) {
            let features = dataset_merge.read_features(repo, batch)?;
            for ((path, file), feature) in batch.iter().zip(features) {
                let content = match merge_feature(&dataset_merge.columns, &feature) {
                    FeatureMerge::Values(values) if feature.ancestor.is_some() => Some(
                        FileContent::New(dataset_merge.encode(pick_values(values, side))),
                    ),
                    _ => file.version(side).cloned().map(FileContent::Stored),
                };
                resolved.push((path.clone(), content));
            }
        }
    }
    repo.stage_blobs(&store_files(repo, resolved)?)
}

pub fn resolve_attribute(
    root: &Path,
    repo: &Repository,
    conflicts: &HashSet<String>,
    attribute: &str,
    version: ConflictVersion,
) -> Result<usize> {
    let mut resolved_paths = Vec::new();
    let mut resolved_contents = Vec::new();
    let mut unmerged = Vec::new();
    let mut unmerged_contents = Vec::new();
    for (dataset, mut files) in unmerged_features(repo)? {
        files.retain(|(path, _)| conflicts.contains(path));
        let dataset_merge = DatasetMerge::in_worktree(root, &dataset)?;
        let Some(column) = dataset_merge.schema.column_by_name(attribute) else {
            continue;
        };
        let column_index = dataset_merge.columns.iter().position(|id| *id == column.id);
        let versions = dataset_merge.read_features(repo, &files)?;
        for ((path, file), feature) in files.into_iter().zip(versions) {
            let FeatureMerge::Values(mut values) = merge_feature(&dataset_merge.columns, &feature)
            else {
                continue;
            };
            let Some(value) = column_index.map(|index| &mut values[index]) else {
                continue;
            };
            if !matches!(value, MergedValue::Conflict { .. }) {
                continue;
            }
            *value = MergedValue::Agreed(pick_value(value.clone(), version));
            let encode = |version| dataset_merge.encode(pick_values(values.clone(), version));
            if has_conflict(&values) {
                unmerged_contents.push(encode(ConflictVersion::Ours));
                unmerged_contents.push(encode(ConflictVersion::Theirs));
                unmerged.push((path, file));
            } else {
                resolved_contents.push(encode(version));
                resolved_paths.push(path);
            }
        }
    }

    let count = resolved_paths.len() + unmerged.len();
    if count == 0 {
        bail!("no feature has a conflict in an attribute named {attribute}");
    }
    let blobs = repo.write_blobs(&unmerged_contents)?;
    for ((_, file), sides) in unmerged.iter_mut().zip(blobs.chunks(2)) {
        file.ours = Some(sides[0].clone());
        file.theirs = Some(sides[1].clone());
    }
    repo.stage_unmerged(&unmerged)?;
    let blobs = repo.write_blobs(&resolved_contents)?;
    let resolved: Vec<(String, Option<String>)> = resolved_paths
        .into_iter()
        .zip(blobs.into_iter().map(Some))
        .collect();
    repo.stage_blobs(&resolved)?;
    Ok(count)
}
