# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased] - 2026-08-02

### Changed

- 2026-12-23: `ggt merge` merges each feature by attribute against the common
  ancestor. Only different values for one attribute, an edit against a delete,
  or one key inserted with different values conflict. Conflicts print the key,
  the attribute and the three values.
- 2026-12-23: Columns added on either side merge. A schema change that does not
  merge is refused before anything changes.
- 2026-12-23: `ggt resolve --ours` and `--theirs` settle only the attributes in
  conflict and keep the other side's edits. They take the whole feature when one
  side deleted it or both inserted its key. `--attribute NAME` resolves one
  attribute.
- 2026-12-23: `ggt pull` fetches and merges the same way as `ggt merge`, and no
  longer follows `pull.rebase`.
- 2026-12-23: `ggt merge` and `ggt pull` write only the changed features to the
  working copy. Features in conflict are no longer on disk.
- 2026-12-23: Legends have Kart's form and file name, so `ggt clone` opens Kart
  repositories of V3 table datasets. Repositories written by earlier versions
  need a new import.
- 2026-12-23: Edits to a Kart dataset without `path-structure.json` keep its
  older feature paths.
- 2026-12-23: `ggt clone` excludes `*.gpkg`, so the working copy is not
  committed to a repository without a `.gitignore`.
- 2026-12-17: Feature files are in git's pack files and index, and no longer on
  disk. The layout inside git is unchanged. A conflicted feature is on disk
  until the merge ends. `ggt` converts an existing repository the first time it
  runs there. For 100,000 points the repository is 26 MB instead of 788 MB, and
  import plus the first commit takes 2 seconds instead of 17. Needs git 2.35.
- 2026-12-17: Committing an edit to every one of 100,000 features takes 4
  seconds instead of 320.
- 2026-12-17: `ggt commit` prints the commit and its message without a line for
  each feature. `ggt reset` discards an import that is not committed, and
  `ggt merge` and `ggt pull` refuse while there is one.
- 2026-12-01: Building needs Rust 1.89. The bundled SQLite is 3.54.1, which
  fixes CVE-2026-119375.
- 2026-11-04: CI and the release workflow call the reusable workflows in
  `GeoLang/.github`. The `ggt-<target>.tar.gz` archives are unchanged.
- 2026-09-16: Public docs match the code. The README says which import names the
  CRS file from the WKT authority and which names it from the source table's srs
  id, and how the working copy picks the srs id it stamps into geometry headers.
  The docs page counts 108 Rust tests, not 82, and its quick start drops a `~`
  that no shell expands inside `GPKG:`.
- README GeoJSON export is a real geometry export, not attributes-only.
- 2026-08-21: `ggt create-workingcopy <path>` honours its path. The path is
  recorded in `.geogit/workingcopy.json` and every command that touches the
  working copy reads it. PostGIS targets are refused instead of half-written.
- 2026-08-15: docs drop "∞ features tracked".
- README command table names `ggt lfs+`, which is the clap name.

### Fixed

- 2026-12-17: `ggt restore` drops features added after the source commit. They
  used to stay.
- 2026-12-17: Features whose paths differ only in case are all stored on Windows
  and macOS.
- 2026-12-17: The working copy records the git tree each dataset was built
  from. `ggt commit` refuses edits to a dataset that plain git changed since,
  and `ggt status` lists it as out of date. Such a commit used to undo the
  change.
- 2026-12-17: Importing over an existing dataset needs `--replace`, which drops
  the features the new file lacks and keeps column ids. It used to leave them
  with every value NULL. `--name` is refused for a source with several tables,
  which all went into one dataset.
- 2026-12-17: Changing a primary key in the working copy moves the feature. The
  old one used to stay.
- 2026-12-17: `ggt diff` fails on a ref that does not exist, where it printed
  "No differences", and takes `a..b` and `a...b`. A single ref is refused.
- 2026-12-17: Exporting into an existing GeoPackage replaces the layer, so
  deleted features are gone from it.
- 2026-12-17: Shapefile polygons with several parts are imported as a
  MultiPolygon. The other parts used to become holes. A missing `.prj` and
  dropped Z values print a warning.
- 2026-12-17: Layers with a dash or a quote in their name, or with a text
  primary key, can be imported. DATE and DATETIME columns keep their type, and
  PostGIS `uuid`, `jsonb` and enum columns are imported as text where they were
  NULL. A table with no primary key, or one of several columns, is refused.
- 2026-12-17: GeoJSON export refuses a dataset that is not in EPSG:4326. It
  wrote projected coordinates as degrees.
- 2026-12-17: Renaming or dropping a column in the working copy no longer sets
  it to NULL in edited features.
- 2026-12-17: `ggt switch`, `merge`, `pull`, `checkout` and
  `create-workingcopy` refuse when the working copy has uncommitted edits. They
  used to delete them. `ggt switch -c` keeps the edits, `ggt restore` rebuilds
  only the datasets it is given, and `ggt reset` discards edits.
  `create-workingcopy` no longer replaces an existing file.
- 2026-12-17: A conflicted merge keeps the other side's edits. `ggt commit` is
  refused until the merge ends, `ggt resolve` needs a version to pick where it
  used to take ours, and a side that deleted the feature resolves to a delete.
  `ggt merge --continue` takes no branch and rebuilds the working copy.
- 2026-12-17: A new feature never replaces one the spatial filter hides. New
  keys start after the largest key in the dataset, and a commit that adds an
  existing key is refused.
- 2026-12-17: Edits to a dataset with a slash in its name are committed. They
  were skipped without a message.
- 2026-12-17: The working copy path and the spatial filter are stored in
  `.git/geogit/`. They were committed in `.geogit/`, so a cloned repository
  could make `ggt switch` delete a file outside it. To keep the settings of an
  existing repository, move both files from `.geogit/` to `.git/geogit/`.
- 2026-10-01: `ggt export --ref` reads every feature and legend through one
  `git cat-file --batch` process instead of one `git show` per file. CSV export
  writes text cells as they are, without added quotes or a 50 byte cut, and the
  shortened text in diff and show no longer panics on a multibyte character. A
  commit with no changes prints "nothing to commit" instead of an empty error.
- 2026-09-23: `ggt export --ref` reads the features and legends straight from
  git and never touches the working tree, and exports carry the dataset
  description in `gpkg_contents`. It used to check the ref out over the
  dataset and back to HEAD, which threw away uncommitted edits to it.
- 2026-09-23: `ggt commit -m msg dataset:pk` commits only that feature and
  leaves the dataset's other edits pending, and a bare `dataset` no longer also
  selects every dataset whose name starts with it. A `dataset:pk` filter used
  to commit nothing.
- 2026-09-23: Importing a table whose title another dataset in the working copy
  already uses keeps both tables. The second one takes its table name as its
  GeoPackage identifier. It used to fail with "FOREIGN KEY constraint failed".
- 2026-09-23: the CRS file stem percent-encodes characters Windows refuses in
  a file name, so `EPSG:4326` is stored as `meta/crs/EPSG%3A4326.wkt`. On
  Windows the colon named an NTFS stream, exports lost the CRS, and git could
  not check the tree out. Repos imported before this need a re-import.
- 2026-09-23: `ggt resolve <path> --with-file` encodes the GeoJSON feature the
  way an import does, as a MessagePack feature with GeoPackage binary geometry.
  It used to write the GeoJSON text over the feature blob.
- 2026-09-23: `ggt export --ref` writes the ref's CRS definitions into the
  export. It used to export with no CRS.
- 2026-09-23: `ggt diff` limits its output to the datasets named after `--`. It
  used to parse the names and ignore them.
- 2026-09-23: The spatial filter excludes features. Imports, `checkout` and
  working copy rebuilds compare each geometry's bounding box with the bbox,
  taken from the GeoPackage binary envelope or measured from the WKB for
  points. It used to read only WKT text geometry, which no import stores.
- 2026-09-23: CLI hints name the `ggt` binary instead of `geogit`.
- 2026-09-16: Stored features follow the Kart dataset v3 encoding. Geometry is a
  MessagePack extension of type 71 instead of an array of integers, blobs are
  MessagePack binary, a geometry taken from a source GeoPackage is rewritten
  with srs id 0 and the envelope Kart requires, and every vector import writes
  its CRS to `meta/crs/<identifier>.wkt`. The working copy registers that CRS in
  `gpkg_spatial_ref_sys` under the srs id Kart would give it, an EPSG code or a
  number in Kart's 200000 to 209199 custom range, and stamps that id into every
  geometry header, so the GeoPackage stays self-consistent. Features written by
  older versions still decode.

- 2026-09-02: `ggt resolve --with ancestor` checks out the merge base of HEAD
  and MERGE_HEAD. It used to check out `MERGE_HEAD~1`, the first parent of the
  merged commit, which is the merge base only when the merged branch is one
  commit ahead.
- `ggt status` and `ggt diff` report the actual feature values of working copy
  edits. Updates and deletes keep their pre-edit row, so diffs show old and new
  values and `ggt commit` writes real values into the tree instead of nulls.

### Removed

- 2026-09-02: The `geogit_core::merge` module, which computed a three-way merge
  over feature deltas. No command called it, and `ggt merge` merges GeoPackage
  bytes through `git merge`.
- 2026-09-02: Shapefile export. `ggt export --list-formats` no longer lists
  SHP, and a `.shp` destination is an error instead of a GeoJSON file written
  next to it.
- `ggt import --all-tables`. Import already reads every table in the source and
  there is no way to select a subset.

## [0.1.0] - 2026-05-30

### Added

- Initial release.
