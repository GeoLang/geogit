# GeoGit

[![CI](https://github.com/GeoLang/geogit/actions/workflows/ci.yml/badge.svg)](https://github.com/GeoLang/geogit/actions)
[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)

Version control for geospatial data on top of Git.

`ggt` imports GeoPackage, Shapefile and PostGIS tables into a Git repository as
one blob per feature row. You edit a GeoPackage working copy in QGIS or any
other GIS, and `ggt` turns the edits into commits. Branches, remotes, push and
pull are plain Git.

## Install

A `v*` tag builds `ggt` for x86_64 and aarch64 Linux and macOS and uploads one
tarball per target to [GitHub Releases](https://github.com/GeoLang/geogit/releases).
To build from a checkout, with Rust 1.89 or later:

```bash
cargo build --release
# binary at target/release/ggt
```

`ggt` runs the `git` on `PATH`, version 2.35 or later, for every repository
operation, and `git-lfs` for `ggt lfs+` and for point cloud and raster tiles.

## Quick Start

```bash
# create a repository and import every feature and attribute table in a GeoPackage
ggt init myproject
cd myproject
ggt import GPKG:../parcels.gpkg
ggt status
ggt commit -m "Initial import"

# branch and edit
ggt switch -c update-parcels
# edit myproject.gpkg, the working copy, in QGIS
ggt diff
ggt commit -m "Update parcel boundaries"

# merge back. The first branch is whatever git's init.defaultBranch names
ggt switch master
ggt merge update-parcels

# inspect
ggt data ls
ggt data info parcels
ggt data schema parcels

# export the committed dataset, format from the extension or a FORMAT: prefix
ggt export parcels output.gpkg
ggt export parcels output.geojson
ggt export parcels CSV:output.csv
```

`ggt export` reads the dataset as last committed or checked out, not uncommitted
edits in the working copy.

## Files, Metadata and Licences

```bash
# version arbitrary files, in the "files" dataset unless --dataset names another
ggt files add report.pdf spec.docx
ggt files add --dataset documents report.pdf
ggt files ls
ggt files rm report.pdf

# XML metadata (ISO 19115, FGDC, or any XML) on a table or file dataset
ggt metadata set parcels metadata.xml
ggt metadata show parcels

# a licence as text, or as XML when the file starts with <
ggt license set parcels LICENSE.txt
ggt license show parcels

ggt commit -m "Add project documents"
```

## How It Works

GeoGit stores every feature row as a [MessagePack](https://msgpack.org/)-encoded
blob inside a Git repository. The layout is modelled on
[Kart](https://kartproject.org/)'s dataset v3. Geometry is a MessagePack
extension of type 71 holding GeoPackage binary with srs id 0, and the CRS of a
vector dataset is written to `meta/crs/<identifier>.wkt`. Characters Windows
refuses in a file name are percent-encoded in the stem, so `EPSG:4326` is
stored as `EPSG%3A4326.wkt`.

A Shapefile import takes that identifier from the authority in the `.prj` file.
A GeoPackage import names the file `EPSG:` plus the srs id the source table uses,
where Kart reads the code out of the WKT, so the two disagree on a GeoPackage
that assigns its own srs ids. The working copy stamps a srs id into every
geometry header: the EPSG code when the identifier has one, and otherwise the
number Kart's hash of the identifier gives, in Kart's 200000 to 209199 custom
range.

`ggt clone` reads a Kart repository of V3 table datasets. Three of Kart's own test
repositories, with integer and text keys, clone, check out, export and commit
edits, and writing every feature again gives Kart's blobs byte for byte. Not read
from a Kart repository:

- a repository in Kart's working directory. Clone it first, because Kart locks
  its index against Git commands
- V2 datasets (`.sno-dataset`)
- `<dataset>/metadata.xml`. `ggt metadata` uses `meta/metadata.xml`
- `meta/tags.json` and `meta/generated-pks.json`, which stay in the repository
- on Windows, any dataset with a CRS, because Kart's `EPSG:4326.wkt` is not a
  file name there

```
myproject/
├── .git/
├── .gitignore                  # *.gpkg, so the working copy is not committed
├── parcels/
│   └── .table-dataset/
│       ├── meta/
│       │   ├── title
│       │   ├── description
│       │   ├── schema.json
│       │   ├── path-structure.json
│       │   ├── metadata.xml    # from ggt metadata set
│       │   ├── license         # from ggt license set, license.xml for XML
│       │   ├── crs/            # CRS definitions in WKT, named by identifier
│       │   └── legend/         # column id mappings for stored features
│       └── feature/
│           ├── A/A/A/B/kU0=    # the feature with primary key 77
│           └── ...
├── documents/
│   └── .file-dataset/
│       ├── meta/
│       └── files/
│           ├── report.pdf
│           └── spec.docx
├── lidar/
│   └── .point-cloud-dataset.v1/tile/   # tracked with git lfs when installed
├── dem/
│   └── .raster-dataset.v1/tile/        # tracked with git lfs when installed
└── myproject.gpkg              # working copy
```

- The files under `feature/` are in Git and not on disk. `ggt` excludes them with
  a Git sparse checkout, and writes them with `git fast-import`. `git ls-files`
  lists them, and `git show :<path>` prints one.
- Unchanged features keep the same blob across commits, so Git stores them once.
- The working copy is a GeoPackage. SQL triggers record inserts, updates and
  deletes, and `ggt commit` writes those rows into the tree.
- `ggt switch`, `reset` and `restore` rebuild the working copy from the tree.
  `merge` and `pull` write only the features they changed, and rebuild a dataset
  whose schema changed. `switch`, `merge` and `pull` refuse when there are uncommitted
  edits. `reset` discards them, and `restore` discards those of the datasets it
  is given. `ggt switch -c` keeps them.
- `ggt create-workingcopy <path>` puts the working copy at another path and
  records it in `.git/geogit/workingcopy.json`.

### Merge

`ggt merge` and `ggt pull` compare each feature with the common ancestor, one
attribute at a time. The geometry is one attribute.

| The two sides | Result |
|---------------|--------|
| edit different attributes of a feature | both edits are kept |
| set an attribute to the same value | merged |
| set an attribute to different values | conflict |
| edit a feature, delete it | conflict |
| insert the same key with different values | conflict |
| add a column on one side or on both | every added column is kept |
| drop a column, leave it unedited | the column is dropped |

The merge is refused, and the repository is left as it was, when the two sides:

- add different columns with the same name
- change the definition of one column differently
- change a column's type or coordinate system on one side
- drop a column that the other side edited or changed
- have different primary keys or feature paths
- add a dataset with the same name, or delete one that the other side changed

A conflict prints the feature's path and key, and the ancestor, our and their
value of each attribute. `ggt conflicts` prints them again.

```bash
ggt merge update-parcels
# parcels/.table-dataset/feature/A/A/A/A/kQE=
#   parcels feature 1
#     zone: ancestor "R1", ours "R2", theirs "C1"
ggt resolve --attribute zone --theirs   # only this attribute
ggt merge --continue                    # or ggt merge --abort
```

Without `--attribute`, `ggt resolve --ours` or `--theirs` takes that side's value
for every attribute in conflict, and keeps the edits of the other side that do
not conflict. When one side deleted the feature, or both inserted its key, it
takes that side's whole feature. `--with ancestor` takes the whole feature from
the common ancestor.
`ggt resolve <path> --with-file feature.geojson` stores one GeoJSON feature
instead. `ggt commit` is refused until the merge ends.

When two branches have merged each other before, they can have several common
ancestors. `ggt` merges those ancestors first with the same rules and compares
with the result. An attribute in conflict between the ancestors takes the value
from their common ancestor.

Files outside `feature/` and the schema, such as metadata, are merged by Git
line by line, with rename detection off.

### Limits

- **Size**: Git rewrites its index, which lists every feature, on each commit.
  Committing one edit takes 0.3 seconds with 100,000 features and 3 seconds with
  a million. Switching branches rebuilds the working copy, which takes 14
  seconds with a million.
- **Diff** between two commits lists changed blob paths only. Feature-level
  diffs with old and new values cover the working copy against the last commit.
  Dataset names after `--` limit either diff to those datasets. A `dataset:pk`
  filter limits it to the dataset, not the feature.
- **Schema evolution** in the working copy is not implemented. A column added or
  dropped there is ignored at commit time. `ggt import --replace` changes the
  schema.
- **Spatial filter** (`--spatial-filter minx,miny,maxx,maxy` on `init` and
  `clone`) is stored in `.git/geogit/spatial-filter.json`, so a clone does not
  inherit it. Imports, `checkout` and
  every working copy rebuild leave out features whose bounding box misses the
  bbox. The tree keeps every feature. The bbox is compared in the dataset's own
  CRS, with no reprojection.
- **PostGIS working copies** are not implemented. `create-workingcopy` refuses a
  `postgresql://` target.

## Supported Formats

| Format | Import | Export |
|--------|--------|--------|
| GeoPackage (.gpkg) | every feature and attribute table | yes |
| Shapefile (.shp) | geometry and .dbf attributes | no |
| PostGIS | every table in `geometry_columns`, untested against a live database | no |
| GeoJSON | no | yes |
| CSV | no | yes |
| Any file | `ggt files add`, stored as is | read from `<dataset>/.file-dataset/files/` |
| LAS/LAZ point cloud | `ggt pointcloud import` | no |
| GeoTIFF raster | `ggt raster import` | no |

## Commands

| Command | Description |
|---------|-------------|
| `ggt init [dir] [--import SRC] [--spatial-filter BBOX]` | Create a repository, optionally importing `SRC`. A relative `SRC` path resolves against `dir`, not the current directory |
| `ggt clone <url> [dest] [--spatial-filter BBOX]` | Clone a remote repository |
| `ggt import <SRC> [--name NAME] [--replace]` | Import `GPKG:file.gpkg`, `SHP:file.shp` or a `postgresql://` connection string. A bare `.gpkg` or `.shp` path also works. `--replace` imports over an existing dataset |
| `ggt status` | Show working copy changes |
| `ggt diff [--stat] [-- DATASETS]` | Feature-level diff of the working copy |
| `ggt diff <base> <target> [--stat] [-- DATASETS]` | Changed blob paths between two commits, also as `<base>..<target>` |
| `ggt commit -m "msg" [datasets]` | Commit working copy changes, optionally only the named datasets or `dataset:pk` features |
| `ggt log [--oneline] [-n N]` | Show commit history |
| `ggt show [commit]` | Show a commit |
| `ggt branch [name] [-d]` | List, create or delete branches |
| `ggt switch <branch> [-c]` | Switch branches, `-c` creates the branch |
| `ggt merge <branch>` | Merge a branch feature by feature, one attribute at a time |
| `ggt merge --continue\|--abort` | Finish or drop a conflicted merge |
| `ggt push [remote] [branch]` | Push, `origin` by default |
| `ggt pull [remote] [branch]` | Fetch and merge like `ggt merge`, `origin` by default |
| `ggt remote add\|remove\|ls` | Manage remotes |
| `ggt reset [target]` | `git reset --hard` to a commit and rebuild the working copy |
| `ggt restore <datasets> [--source REF]` | Restore datasets from a commit |
| `ggt checkout [datasets]` | Write datasets from the tree into the working copy |
| `ggt create-workingcopy <path>` | Create the GeoPackage working copy at `<path>` |
| `ggt conflicts [ls\|abort]` | List merge conflicts with their values, or abort the merge |
| `ggt resolve [path] [--with STRATEGY] [--ours] [--theirs] [--attribute NAME] [--with-file FILE]` | Resolve conflicts, all of them when no path is given. `STRATEGY` is `ours`, `theirs`, `ancestor`, `delete` or `workingcopy`. `--ours` and `--theirs` keep the other side's edits that do not conflict. `--attribute` resolves one attribute. `--with-file` needs a feature path and a GeoJSON feature |
| `ggt export <ds> <path> [--ref REF]` | Export to GPKG, GeoJSON or CSV. `--ref` reads the schema, CRS, description and features from `REF` and leaves the working tree alone. `--list-formats` prints the format names |
| `ggt data ls\|info\|schema` | Inspect datasets |
| `ggt files add\|ls\|rm` | Manage versioned files |
| `ggt metadata set\|show` | Dataset XML metadata |
| `ggt license set\|show` | Dataset licence |
| `ggt pointcloud import\|ls\|info` | Point cloud datasets (LAS/LAZ) |
| `ggt raster import\|ls\|info` | Raster datasets (GeoTIFF) |
| `ggt lfs+ ls-files\|fetch\|gc` | Git LFS objects: list, fetch from `origin`, prune |
| `ggt version` | Show the version |

## Crates

| Crate | Purpose |
|-------|---------|
| `geogit-encoding` | MessagePack feature encoding, geometry, paths, schemas, CRS |
| `geogit-core` | Dataset model and feature diffs |
| `geogit-git` | Git object storage through the `git` command |
| `geogit-wc` | GeoPackage working copy and change tracking |
| `geogit` | The `ggt` binary |

## License

AGPL-3.0-or-later, see [LICENSE](LICENSE).

Copyright (C) 2026 Grok Image Compression Inc.
