# AWE changes to acadrust

This branch (`awe/0.6.8`) is **acadrust 0.6.8** (upstream tag commit
`afffe4697b09f31f24080cc7a2a44928caeb3640`, <https://github.com/hakanaktt/acadrust>)
plus the fixes AWE made for its CAD product, licensed under the Mozilla Public
License 2.0 (see `LICENSE`). AWE's changes are commits on top of the upstream
release commit, so `git log afffe46..awe/0.6.8` and `git diff afffe46 awe/0.6.8`
show every change.

AWE publishes this source to meet MPL-2.0 §3.2: every AWE CAD build that
contains acadrust is built from a commit of this repository. AWE's own code is a
separate "Larger Work" (MPL-2.0 §3.3) and is not part of this repository.

Each fix carries an `AWE (T20/<id>)` or `AWE (T43/<id>)` comment where its
logic changed (`grep -rn "AWE (T" src` lists them); pure plumbing such as an
added argument at a call site is not commented. The IDs (F1, F4, F5, M1…) are
AWE's internal defect IDs. All regression tests in `tests/awe_*.rs` build their
drawings in code; no customer drawing is included.

## Modified files

| File | Change | Why |
|---|---|---|
| `AWE-CHANGES.md` | New file (this one). | MPL-2.0 notice of modifications. |
| `tests/awe_t20_regressions.rs` | New file. | Regression tests for every AWE fix below, on synthetic drawings built in code. |
| `src/io/dwg/dwg_stream_writers/object_writer/common.rs` | **F1.** `write_common_entity_data` takes the entity's `layer_handle`; `entity_layer_handle` writes that handle when it names a layer record whose name agrees with `layer` (same name, or a per-viewport override record `<layer> @ <n>`), else falls back to the old name lookup. New helper `layer_name_agrees`. | The DWG reader resolves an entity that references an override record `X @ 7` to the base name `X` but keeps the record handle. The writer resolved by name only, so every such entity moved to layer `X` when it was re-encoded or saved to another version (249 HATCH in the T06 corpus). |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs`, `mod.rs`, `native_architecture.rs` | **F1.** Pass `layer_handle` to `write_common_entity_data` at every call site; vertices of 2D/3D polylines pass their parent's handle. | Plumbing for the fix above. |
| `src/io/dwg/dwg_document_builder.rs` | **F5.** When the header DIMLTYPE / DIMLTEX1 / DIMLTEX2 handle read from a DWG is null, set the matching `dim_linetype*_name` to `""`. | The names default to `"ByBlock"`; a null handle left that default in place and the writer then resolved it to the BYBLOCK linetype, so "not set" became BYBLOCK on every save. `""` is also what DXF stores for an unset value. |
| `src/io/dwg/dwg_stream_readers/object_reader/objects.rs`, `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **F5.** R2010+ TABLESTYLE: the reader keeps bit 8 of the flags long only in `modern_unknown_long1` (not in `flags`); the writer ORs that bit back into the flags long. | AutoCAD writes 8 there (also the `TableStyle::new` default). The writer stripped bit 8 as a stale flag, so every R2010+ table style changed on save (`flags` 0x8 to 0). The title/header suppression bits still come from `flags`. |

## Investigated, no code change

| ID | T06 finding | Finding in T20 | Test |
|---|---|---|---|
| F4 | One BLOCK_RECORD lost 22 of 786 `insert_handles` (and their count bytes) on save. | The 22 handles are not in the source file's handle map: they reference erased INSERTs. `block_insert_handles` in `object_writer/mod.rs` keeps every live INSERT in source order and drops only references to entities that do not exist, with one count byte per handle. Correct behaviour. | `f4_insert_list_keeps_live_inserts_in_order_and_drops_dangling_ones` |
| F5 | DimStyle / VPort `xref_reference` true to false when an AC1018 file is saved as AC1032. | The flag is the pre-R2007 "64-flag" (referenced). R2007+ records have no such bit (`read_xref_table_flags` / `write_xref_table_flags`), so the target format cannot hold it. Inherent to the version change, not a reader error. | — |
| F5 | `Leader.text_height` 0 to the default when an AC1018 file is saved as AC1032. | R2010+ LEADER records do not store the annotation box height/width; the reader keeps `Leader::new()`'s defaults for them. Inherent to the version change; the value is still written for R13–R2007. | — |
| F5 | DIMSTYLE `DIMJOGANG` filled with its default when an AC1018 file is saved as AC1032. | The variable exists only from R2007; the writer must write a value. Expected. | — |

## T43 changes (MTEXT background fill, AutoCAD refusals)

| File | Change | Why |
|---|---|---|
| `tests/awe_t43_regressions.rs` | New file. | Regression tests for the T43 fixes, on synthetic drawings built in code. |
| `src/io/dxf/writer/section_writer.rs` | **M1.** MTEXT background fill is written as AutoCAD writes it: `90, 63, [421], 45, 441`. 63 is always written (the nearest ACI when the colour is a true colour, which follows in 421), 441 is written even when 0, and the group is written only for DXF AC1018 and later. | The writer emitted `90, 45, 421` (no 63, no 441 when 0). AutoCAD 2023 rejects such an MTEXT with "Xdata wasn't read" and discards the whole DXF (T07: c001 exported as DXF did not open; adding 63/441 to its 557 masked MTEXT made it open with AUDIT clean). Before AC1018 the codes do not exist. |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **M2.** R2018+ MTEXT: the redundant block of a non-annotative MTEXT now repeats `extents_width` / `extents_height` instead of writing 0. | AutoCAD repeats the laid-out extents there. With 0 every re-encoded MTEXT lost them and was 16 bytes shorter than AutoCAD's record. After the fix, the data and string streams of all 382 MTEXT of a native AC1032 test file re-encode bit-for-bit as AutoCAD wrote them (0 of 382 before). AutoCAD still opened files with 0 here, so this is fidelity, not a refusal cause. The background-fill fields of the DWG writer needed no change: re-encoding a native AC1018 file reproduces AutoCAD's MTEXT bits, background fill included, except the trailing NUL of pre-R2007 strings (see "Investigated, no code change" below). |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs`, `src/io/dwg/dwg_writer.rs` | **M3.** New helper `named_object_entry` (a record under a named-object dictionary entry). When the header CMATERIAL does not name a written record, the DWG writer stores the `ACAD_MATERIAL` / `ByLayer` material instead of a null handle. | CMATERIAL exists from R2007. A drawing read from an AC1018 file has none, so saving it as AC1032 wrote a null current material. AutoCAD stores ByLayer there (the native AC1032 test file does), and a null one is the leading suspect for AutoCAD refusing c001 saved as DWG 2018: T07 showed that `-INSERT` of that file (which reads entities, tables and blocks but does not open it as a document) works and AUDITs clean, so the fault is at document level. |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | **M4.** R2007+ LAYER: when a layer's material does not name a written record, the writer stores the `ACAD_MATERIAL` / `Global` material instead of a null handle. | The layer material reference exists from R2007; layers read from an AC1018 file have none (146 null in c001 saved as DWG 2018). AutoCAD gives every layer the Global material (all 23 layers of the native AC1032 test file). |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | **M5.** R2007+ VPORT table record: when the visual style does not name a written record, the writer stores the `ACAD_VISUALSTYLE` / `2dWireframe` style instead of a null handle. | The reference exists from R2007; the `*Active` configuration read from an AC1018 file has none. AutoCAD stores 2dWireframe (the native AC1032 test file does). Like M3, it is read when a drawing is opened as a document, not by `-INSERT`. |
| `src/io/dwg/dwg_stream_writers/object_writer/common.rs` | **M6.** A VISUALSTYLE written in the R2010+ layout no longer carries the ACAD `AcDbSavedByObjectVersion` marker (new helper `strip_saved_by_object_version`, applied in the common object header for the VISUALSTYLE class on R2010+ targets; the pre-R2010 path keeps adding exactly one marker). | AutoCAD marks a visual style it saves down to the pre-R2010 layout with that marker; the writer's own pre-R2010 path adds it for the same reason. All 25 visual styles of c001 (AC1018) carry it, and saving the drawing as AC1032 wrote them in the R2010+ layout with the marker still attached, which tells a reader to parse the new layout as the old one. Visual styles are read when a drawing is opened (the active viewport uses one), not by `-INSERT`. After the fix every c001 visual style saved as AC1032 has the size of the same-named style in a native AC1032 file and differs from it only in its handle, class number and a few property values. |

### T43: investigated, no code change

| Topic | Finding | Evidence |
|---|---|---|
| DWG MTEXT background fill (flags BL 90, scale BD 45, colour CMC 63 incl. true colour, transparency BL 441) | Reader and writer agree with AutoCAD. Re-encoding all 3 953 MTEXT of a native AC1018 file (557 with a true-colour mask) reproduces AutoCAD's bits except the trailing NUL below; with M2, all 382 MTEXT of a native AC1032 file re-encode bit for bit. | Bit comparison of re-encoded records against the source records (data and string streams). |
| Pre-R2007 strings (TV) | AutoCAD counts and writes a trailing NUL; acadrust writes the text without it, so every re-encoded AC1018 record that holds a string is one byte per string shorter. AutoCAD 2023 opened such files (T07: the AC1018 `reencode` variant of c001 opened clean). Left as is. | Same comparison: the only difference in TEXT/MTEXT/ATTDEF and in every dynamic-block and associative object of c001 is that byte. |
| VISUALSTYLE property operation flags | The three modifier styles EdgeColorOff, JitterOff and OverhangOff read from AC1018 carry no per-property operation flags; saved as AC1032 they get 0 where AutoCAD writes 1. The record layout is valid; only how these internal styles combine changes. Left as is. | Model comparison with the same-named styles of a native AC1032 file. |
| Header INTERFEREOBJVS / INTERFEREVPVS / DRAGVS | Always written as null handles (not modelled). A native AC1032 file saved with them null opens clean in AutoCAD 2023 (T07, `c002-ac1032.same`). Left as is. | — |
| Object encoders on R2010+ | Re-encoding every object and table record of a native AC1032 file reproduces AutoCAD's data and string streams for all object types it holds (dictionaries, layouts, visual styles, materials, table and multileader styles, scales, XRecords, dynamic-block objects…), except 3 layers, 2 block records (F4), 1 dimension style and 3 control objects. | Bit comparison with `ACADRUST_RAW_ALL` capturing the source records. |
