use geogit_encoding::feature::StoredFeature;
use geogit_encoding::geometry::geometry_value_to_geojson;
use geogit_encoding::legend::Legend;
use geogit_encoding::path::PathStructure;
use geogit_encoding::schema::Schema;
use geogit_encoding::value::ColumnValue;

// koordinates/kart tests/data/points.tgz, repo commit 1582725, feature nz_pa_points_topo_150k/.table-dataset/feature/A/A/A/A/kQ0=
const KART_POINT_FEATURE: &[u8] = include_bytes!("fixtures/kart_point_feature.msgpack");
// koordinates/kart tests/data/polygons.tgz, repo commit 3f7166e, feature nz_waca_adjustments/.table-dataset/feature/A/F/b/4/kc4AFb4f
const KART_POLYGON_FEATURE: &[u8] = include_bytes!("fixtures/kart_polygon_feature.msgpack");

fn geometry_bytes(value: &ColumnValue) -> &[u8] {
    match value {
        ColumnValue::Geometry(data) => data,
        other => panic!("expected a geometry value, got {other:?}"),
    }
}

#[test]
fn decodes_kart_point_feature() {
    let feature = StoredFeature::from_msgpack(KART_POINT_FEATURE).unwrap();
    assert_eq!(
        feature.legend_hash,
        "5836ddaa0c9e5dd4438f730f30d4eb45d7dc615e"
    );
    assert_eq!(feature.values.len(), 5);

    let geometry = geometry_bytes(&feature.values[0]);
    assert_eq!(&geometry[0..2], b"GP");
    assert_eq!(geometry[3] >> 1 & 0x07, 0);
    assert_eq!(&geometry[4..8], &[0, 0, 0, 0]);

    let json = geometry_value_to_geojson(&feature.values[0]);
    assert_eq!(json["type"], "Point");
    assert!((json["coordinates"][0].as_f64().unwrap() - 177.617_035_916_675_23).abs() < 1e-9);
    assert!((json["coordinates"][1].as_f64().unwrap() + 37.870_441_856_462_22).abs() < 1e-9);

    assert_eq!(feature.values[1], ColumnValue::Integer(2_426_283));
    assert_eq!(feature.values[2], ColumnValue::Null);
    assert_eq!(feature.values[3], ColumnValue::Text("N".into()));
    assert_eq!(feature.values[4], ColumnValue::Null);
}

#[test]
fn decodes_kart_polygon_feature() {
    let feature = StoredFeature::from_msgpack(KART_POLYGON_FEATURE).unwrap();
    assert_eq!(
        feature.legend_hash,
        "efc9d810390e434ae25a63da0138f4f74423a87d"
    );
    assert_eq!(feature.values.len(), 4);

    let geometry = geometry_bytes(&feature.values[0]);
    assert_eq!(&geometry[0..2], b"GP");
    assert_eq!(geometry[3] >> 1 & 0x07, 1);
    assert_eq!(&geometry[4..8], &[0, 0, 0, 0]);
    let min_x = f64::from_le_bytes(geometry[8..16].try_into().unwrap());
    assert!((min_x - 175.350_319_216_7).abs() < 1e-9);

    let json = geometry_value_to_geojson(&feature.values[0]);
    assert_eq!(json["type"], "MultiPolygon");

    assert_eq!(
        feature.values[1],
        ColumnValue::Text("2011-03-25T07:30:45".into())
    );
    assert_eq!(feature.values[2], ColumnValue::Null);
    assert_eq!(feature.values[3], ColumnValue::Integer(1122));
}

#[test]
fn reencodes_kart_features_byte_for_byte() {
    for fixture in [KART_POINT_FEATURE, KART_POLYGON_FEATURE] {
        let feature = StoredFeature::from_msgpack(fixture).unwrap();
        assert_eq!(feature.to_msgpack(), fixture);
    }
}

#[test]
fn decodes_feature_written_before_the_geometry_extension() {
    let gpkg_bytes = geogit_encoding::geometry::wkt_to_gpkg_bytes("POINT(1 2)").unwrap();
    // the derived Serialize wrote a blob as an array of integers
    let old_shape = rmp_serde::to_vec(&("abc123", vec![gpkg_bytes.clone()])).unwrap();

    let feature = StoredFeature::from_msgpack(&old_shape).unwrap();
    assert_eq!(feature.legend_hash, "abc123");
    assert_eq!(feature.values[0], ColumnValue::Blob(gpkg_bytes));

    let json = geometry_value_to_geojson(&feature.values[0]);
    assert_eq!(json["type"], "Point");
    assert_eq!(json["coordinates"][0], 1.0);
    assert_eq!(json["coordinates"][1], 2.0);
}

// the dataset the point feature is from, legend 5836ddaa0c9e5dd4438f730f30d4eb45d7dc615e
const KART_POINT_LEGEND: &[u8] = include_bytes!("fixtures/kart_points_dataset/legend.msgpack");
const KART_POINT_SCHEMA: &[u8] = include_bytes!("fixtures/kart_points_dataset/schema.json");

#[test]
fn a_schema_gives_the_legend_kart_wrote_for_it() {
    let schema: Schema = serde_json::from_slice(KART_POINT_SCHEMA).unwrap();
    let legend = Legend::from_msgpack(KART_POINT_LEGEND).unwrap();
    assert_eq!(legend.primary_key_columns.len(), 1);
    assert_eq!(legend.value_columns.len(), 5);

    assert_eq!(schema.legend(), legend);
    assert_eq!(schema.legend().to_msgpack(), KART_POINT_LEGEND);
    assert_eq!(legend.hash(), "5836ddaa0c9e5dd4438f730f30d4eb45d7dc615e");
}

#[test]
fn features_without_a_path_structure_have_karts_legacy_paths() {
    // kart's MsgpackHashPathEncoder uses the first two bytes of sha256(msgpack([13]))
    let path = PathStructure::KART_LEGACY.feature_path(&[ColumnValue::Integer(13)]);
    assert_eq!(path, "2c/87/kQ0=");
}
