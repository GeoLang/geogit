use std::collections::HashMap;

use geogit_encoding::schema::{Column, Schema};
use geogit_encoding::value::ColumnValue;
use uuid::Uuid;

pub type ColumnValues = HashMap<Uuid, ColumnValue>;

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureVersions {
    pub ancestor: Option<ColumnValues>,
    pub ours: Option<ColumnValues>,
    pub theirs: Option<ColumnValues>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FeatureMerge {
    Deleted,
    EditedAndDeleted,
    Values(Vec<MergedValue>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MergedValue {
    Agreed(ColumnValue),
    Conflict {
        ancestor: Option<ColumnValue>,
        ours: ColumnValue,
        theirs: ColumnValue,
    },
}

pub fn merge_feature(columns: &[Uuid], versions: &FeatureVersions) -> FeatureMerge {
    let ancestor = versions.ancestor.as_ref();
    let (ours, theirs) = match (&versions.ours, &versions.theirs) {
        (Some(ours), Some(theirs)) => (ours, theirs),
        (Some(kept), None) | (None, Some(kept)) => {
            return if edited_columns(columns, ancestor, kept).is_empty() {
                FeatureMerge::Deleted
            } else {
                FeatureMerge::EditedAndDeleted
            };
        }
        (None, None) => return FeatureMerge::Deleted,
    };
    FeatureMerge::Values(
        columns
            .iter()
            .map(|column| {
                merge_value(
                    ancestor.map(|values| values.get(column).unwrap_or(&ColumnValue::Null)),
                    ours.get(column),
                    theirs.get(column),
                )
            })
            .collect(),
    )
}

fn merge_value(
    ancestor: Option<&ColumnValue>,
    ours: Option<&ColumnValue>,
    theirs: Option<&ColumnValue>,
) -> MergedValue {
    match (ours, theirs) {
        (None, None) => MergedValue::Agreed(ColumnValue::Null),
        (Some(value), None) | (None, Some(value)) => MergedValue::Agreed(value.clone()),
        (Some(ours), Some(theirs)) if ours == theirs || ancestor == Some(theirs) => {
            MergedValue::Agreed(ours.clone())
        }
        (Some(ours), Some(theirs)) if ancestor == Some(ours) => MergedValue::Agreed(theirs.clone()),
        (Some(ours), Some(theirs)) => MergedValue::Conflict {
            ancestor: ancestor.cloned(),
            ours: ours.clone(),
            theirs: theirs.clone(),
        },
    }
}

pub fn edited_columns(
    columns: &[Uuid],
    ancestor: Option<&ColumnValues>,
    edited: &ColumnValues,
) -> Vec<Uuid> {
    let value_in = |values: Option<&ColumnValues>, column: &Uuid| {
        values
            .and_then(|values| values.get(column))
            .cloned()
            .unwrap_or(ColumnValue::Null)
    };
    columns
        .iter()
        .filter(|column| value_in(ancestor, column) != value_in(Some(edited), column))
        .copied()
        .collect()
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SchemaMergeError {
    #[error("the primary key is different on the two sides")]
    PrimaryKey,
    #[error("column {0} was changed on both sides")]
    ChangedTwice(String),
    #[error("the type or coordinate system of column {0} was changed on one side")]
    Retyped(String),
    #[error("column {0} was dropped on one side and changed on the other")]
    DroppedAndChanged(String),
    #[error("the two sides have different columns with the name {0}")]
    SameName(String),
}

pub fn merge_schemas(
    ancestor: &Schema,
    ours: &Schema,
    theirs: &Schema,
) -> Result<Schema, SchemaMergeError> {
    let primary_key = |schema: &Schema| -> Vec<(Uuid, Option<u32>)> {
        schema
            .primary_key_columns()
            .iter()
            .map(|column| (column.id, column.primary_key_index))
            .collect()
    };
    if primary_key(ours) != primary_key(theirs) {
        return Err(SchemaMergeError::PrimaryKey);
    }

    let (first, second) = if ours.column_ids() == ancestor.column_ids() {
        (theirs, ours)
    } else {
        (ours, theirs)
    };
    let only_in_second = second
        .0
        .iter()
        .filter(|column| first.column_by_id(&column.id).is_none());

    let mut merged: Vec<Column> = Vec::new();
    for column in first.0.iter().chain(only_in_second) {
        let in_ancestor = ancestor.column_by_id(&column.id);
        let in_both = first
            .column_by_id(&column.id)
            .zip(second.column_by_id(&column.id));
        let kept = match (in_both, in_ancestor) {
            (Some((first, second)), _) => merge_column(in_ancestor, first, second)?,
            (None, None) => column,
            (None, Some(unchanged)) if unchanged == column => continue,
            (None, Some(_)) => {
                return Err(SchemaMergeError::DroppedAndChanged(column.name.clone()));
            }
        };
        // sqlite column names ignore case
        if merged
            .iter()
            .any(|other| other.name.eq_ignore_ascii_case(&kept.name))
        {
            return Err(SchemaMergeError::SameName(kept.name.clone()));
        }
        merged.push(kept.clone());
    }
    Ok(Schema(merged))
}

fn merge_column<'a>(
    ancestor: Option<&Column>,
    first: &'a Column,
    second: &'a Column,
) -> Result<&'a Column, SchemaMergeError> {
    if first == second {
        return Ok(first);
    }
    if first.data_type != second.data_type || first.geometry_crs != second.geometry_crs {
        return Err(SchemaMergeError::Retyped(first.name.clone()));
    }
    if ancestor == Some(first) {
        return Ok(second);
    }
    if ancestor == Some(second) {
        return Ok(first);
    }
    Err(SchemaMergeError::ChangedTwice(first.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use geogit_encoding::feature::StoredFeature;
    use geogit_encoding::schema::DataType;

    fn column(name: &str) -> Column {
        Column {
            id: Uuid::new_v4(),
            name: name.into(),
            data_type: DataType::Text,
            primary_key_index: None,
            geometry_type: None,
            geometry_crs: None,
            size: None,
            length: None,
            precision: None,
            scale: None,
            timezone: None,
        }
    }

    fn names(schema: &Schema) -> Vec<&str> {
        schema.0.iter().map(|column| column.name.as_str()).collect()
    }

    #[test]
    fn columns_added_on_both_sides_are_both_kept() {
        let ancestor = Schema(vec![column("name")]);
        let with = |extra: &str| Schema(vec![ancestor.0[0].clone(), column(extra)]);
        let merged = merge_schemas(&ancestor, &with("height"), &with("notes")).unwrap();
        assert_eq!(names(&merged), ["name", "height", "notes"]);

        assert_eq!(
            merge_schemas(&ancestor, &with("notes"), &with("Notes")).unwrap_err(),
            SchemaMergeError::SameName("Notes".into())
        );
    }

    #[test]
    fn a_column_renamed_on_one_side_and_dropped_on_the_other_is_refused() {
        let ancestor = Schema(vec![column("name"), column("height")]);
        let dropped = Schema(vec![ancestor.0[0].clone()]);
        let mut renamed = ancestor.clone();
        renamed.0[1].name = "elevation".into();

        let merged = merge_schemas(&ancestor, &ancestor, &dropped).unwrap();
        assert_eq!(names(&merged), ["name"]);
        let merged = merge_schemas(&ancestor, &renamed, &ancestor).unwrap();
        assert_eq!(names(&merged), ["name", "elevation"]);
        assert_eq!(
            merge_schemas(&ancestor, &renamed, &dropped).unwrap_err(),
            SchemaMergeError::DroppedAndChanged("elevation".into())
        );
    }

    #[test]
    fn a_different_column_definition_or_key_is_refused() {
        let ancestor = Schema(vec![column("name")]);
        let changed = |change: fn(&mut Column)| {
            let mut schema = ancestor.clone();
            change(&mut schema.0[0]);
            schema
        };
        let short = changed(|column| column.length = Some(10));
        let long = changed(|column| column.length = Some(99));
        let number = changed(|column| column.data_type = DataType::Integer);
        let key = changed(|column| column.primary_key_index = Some(0));

        for (theirs, error) in [
            (&long, SchemaMergeError::ChangedTwice("name".into())),
            (&number, SchemaMergeError::Retyped("name".into())),
            (&key, SchemaMergeError::PrimaryKey),
        ] {
            assert_eq!(merge_schemas(&ancestor, &short, theirs).unwrap_err(), error);
        }
    }

    // koordinates/kart tests/data/points.tgz, repo commit 1582725, feature nz_pa_points_topo_150k/.table-dataset/feature/A/A/A/A/kQ0=
    const KART_POINT_FEATURE: &[u8] =
        include_bytes!("../../geogit-encoding/tests/fixtures/kart_point_feature.msgpack");

    #[test]
    fn merged_kart_feature_keeps_the_kart_bytes_around_the_edits() {
        let feature = StoredFeature::from_msgpack(KART_POINT_FEATURE).unwrap();
        let columns: Vec<Uuid> = feature.values.iter().map(|_| Uuid::new_v4()).collect();
        let with_edit = |index: usize, value: ColumnValue| {
            let mut values: ColumnValues = columns
                .iter()
                .copied()
                .zip(feature.values.iter().cloned())
                .collect();
            values.insert(columns[index], value);
            Some(values)
        };
        let merged = merge_feature(
            &columns,
            &FeatureVersions {
                ancestor: with_edit(2, ColumnValue::Null),
                ours: with_edit(3, ColumnValue::Text("Y".into())),
                theirs: with_edit(4, ColumnValue::Bool(true)),
            },
        );
        let FeatureMerge::Values(values) = merged else {
            panic!("expected merged values, got {merged:?}");
        };
        let values = values
            .into_iter()
            .map(|value| match value {
                MergedValue::Agreed(value) => value,
                conflict => panic!("unexpected {conflict:?}"),
            })
            .collect();
        let encoded = StoredFeature {
            legend_hash: feature.legend_hash,
            values,
        }
        .to_msgpack();

        // msgpack writes "N" as a1 4e, "Y" as a1 59, null as c0 and true as c3
        let (unedited, tail) = KART_POINT_FEATURE.split_at(KART_POINT_FEATURE.len() - 3);
        assert_eq!(tail, [0xa1, 0x4e, 0xc0]);
        assert_eq!(encoded, [unedited, &[0xa1, 0x59, 0xc3]].concat());
    }
}
