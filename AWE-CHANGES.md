# AWE changes to acadrust

> Published source: <https://github.com/NamDuongARC/acadrust>, branch `awe/0.6.8` (MPL-2.0 §3.2). Keep it in sync before every release.

This directory is a vendored copy of **acadrust 0.6.8** (crates.io package
`acadrust-0.6.8.crate`, sha256
`eb201e11e1c75584e4deefc2b30afb83e2f34d16338733439d38664cb9599929`, upstream git
`afffe4697b09f31f24080cc7a2a44928caeb3640`, <https://github.com/hakanaktt/acadrust>),
licensed under the Mozilla Public License 2.0 (see `LICENSE`).

AWE modified the files listed below. Under MPL-2.0 §3, the source of every
file in this directory (modified or not) must be made available under MPL-2.0
to anyone who receives an AWE CAD build that contains this code. AWE's own
code outside `third_party/acadrust/` is a separate "Larger Work" and is not
covered by that obligation.

Each fix carries an `AWE (T20/<id>)`, `AWE (T43/<id>)`, `AWE (T72/<id>)`, `AWE (T126/<id>)`, `AWE (T140/<id>)`, `AWE (T213/<id>)` or `AWE (T275/<id>)` comment where its
Each fix carries an `AWE (T20/<id>)`, `AWE (T43/<id>)`, `AWE (T72/<id>)`, `AWE (T126/<id>)`, `AWE (T140/<id>)`, `AWE (T213/<id>)`, `AWE (T276)`, `AWE (T292)`, `AWE (T292b)`, `AWE (T319)`, `AWE (T483)` or `AWE (T499)` comment where its
logic changed (`grep -rn "AWE (T" third_party/acadrust` lists them); pure
plumbing such as an added argument at a call site is not commented. The
complete diff is `git diff <baseline commit> -- third_party/acadrust`. The
defect IDs (F1, F4, F5) refer to `spikes/dwg-roundtrip/REPORT.md` §8, the IDs
M1… to its §12 (T43), the IDs S1… to its §13 (T72), in the AWE CAD repository; the IDs G1…
and V1… to `docs/qa/g0-gate-2026-11.md` (T126, T140).

## Baseline commit

The first commit that adds this directory is the unmodified package. Git
normalised line endings from CRLF to LF on commit, as upstream's own
`.gitattributes` (`* text=auto`) asks; apart from that the tree is byte-for-byte
the package (`diff -r --strip-trailing-cr` against the extracted `.crate`
reports no difference). Files that upstream's `.gitignore` excludes (its public
test fixtures and `Cargo.lock`) were force-added so the copy is complete.

## Modified files

| File | Change | Why |
|---|---|---|
| `Cargo.toml` | Added an empty `[workspace]` table. | The AWE CAD root `Cargo.toml` is a workspace; without this, `cargo test` inside this directory fails because Cargo finds the parent workspace. No effect on the library. |
| `AWE-CHANGES.md` | New file (this one). | MPL-2.0 notice of modifications. |
| `Cargo.toml` | Added the `[[test]]` target `awe_t20_regressions`. | The packaged manifest sets `autotests = false`, so new test files must be listed. |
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
| `Cargo.toml` | Added the `[[test]]` target `awe_t43_regressions`. | `autotests = false`, see above. |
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

## T72 changes (AutoCAD-visible round-trip defects)

| File | Change | Why |
|---|---|---|
| `Cargo.toml` | Added the `[[test]]` target `awe_t72_regressions`. | `autotests = false`, see above. |
| `tests/awe_t72_regressions.rs` | New file. | Regression tests for the T72 fixes, on synthetic drawings built in code. |
| `src/entities/insert.rs` | **S1.** New `Insert::attributes_follow()`: true when the INSERT has attributes or was read with a SEQEND of its own. | AutoCAD keeps the "attributes follow" flag and the SEQEND of an INSERT whose ATTRIBs were all erased. c001 has 8 such INSERTs inside block definitions; every DWG and DXF save dropped their SEQEND (AutoCAD counted 628 SEQEND inside blocks in the source, 620 after a save). |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **S1.** The DWG INSERT/MINSERT writer uses `attributes_follow()` for the has-attribs bit, the owned-object count, the SEQEND handle and the SEQEND record. | It used `has_attributes()`, so an INSERT with a SEQEND and no ATTRIB was written without the flag and without its SEQEND. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/writer/mod.rs`, `src/io/dxf/writer/r12.rs` | **S1.** The DXF writers (R2000+ and R12) write `66 1` and the SEQEND for such an INSERT, and count its handle. | Same defect in DXF. |
| `src/io/dwg/dwg_document_builder.rs` | **S1.** The post-pass that attaches SEQEND handles to INSERTs also runs when the drawing has no ATTRIB at all. | It ran only when some ATTRIB was pending, so in a drawing without attributes the SEQEND of such an INSERT was lost on read. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/writer/mod.rs` | **S2.** A 2D heavy polyline is always written as POLYLINE + VERTEX + SEQEND; removed the upstream down-save of plain ones to LWPOLYLINE for R2000+ (`polyline2d_downsaves_to_lwpolyline`, `write_polyline2d_as_lwpolyline`) and its handle budget. A VERTEX now carries 40/41 whenever the polyline has a non-zero default width, even when its own width is 0. | AutoCAD's DXFOUT keeps heavy polylines. The down-save changed the entity type of 404 of the 438 POLYLINE inside c001's blocks and dropped their VERTEX/SEQEND (AutoCAD counted POLYLINE 438 -> 34, VERTEX 1544 -> 656 after a DXF save). The vertex width rule keeps a 0-width vertex at 0: the DXF reader gives a VERTEX without 40/41 the polyline default. |
| `tests/issue63.rs` | **S2.** `plain_polyline2d_downsaves_to_lwpolyline_r2000_plus` and `empty_polyline2d_still_downsaves_without_children` replaced by `plain_polyline2d_keeps_legacy_form_r2000_plus` and `empty_polyline2d_keeps_legacy_form`. | They asserted the upstream down-save that S2 removes. |
| `src/io/dwg/dwg_stream_writers/object_writer/associative.rs`, `object_writer/mod.rs` | **S3.** New `AssocUpgrade`, built once per R2013+ save: for every associative ACTION below class version 2 whose parameter-based action body (array, array-modify, surface, annotation, smart-centre) holds parameters or values, the writer writes the ACTION at class version 2 with the body's parameters as `owned_parameters` and its values, gives those parameters the ACTION as owner, writes the body's action-body version as at least 2 and its owning network at class version 2 with an empty owned-action list. Those moved parameters carry `is_r2013 = 1`, as in AutoCAD's copy; other action parameters keep their value. | Before R2013 the action body owns the parameters; from R2013 the action does, and the body stores none (the writer already skipped the parameter body for R2013+). Saving c001 (two associative rectangular arrays, AC1018) as DWG 2018 therefore wrote parameters owned by nobody, and AutoCAD 2023 refused the drawing (ErrorStatus 53, RECOVER crashed). Found by bisecting: AutoCAD's own SAVEAS 2018 of c001, re-written by acadrust, opens; replacing its objects by c001's, one type at a time, then one network at a time, fails exactly for the two array networks. The new layout copies what AutoCAD's 2018 copy holds for the same handles (only the `status`/`geometry_status` evaluation flags still differ). |
| `src/io/dwg/dwg_stream_writers/object_writer/class_object.rs` | **S4.** A MENTALRAYRENDERSETTINGS of a drawing read from a pre-R2013 DWG is written to R2013+ with its stored class version unchanged. | The reader models the stored class version one lower for R2013+ files and the writer adds the one back. A record read from an older file holds the stored value itself, so an upgrade wrote it one too high (c001: 3 instead of 2, which is what AutoCAD's own 2018 copy stores). AutoCAD 2023 refuses a drawing with that record (same bisection as S3). Native R2013+ drawings are unchanged; the DXF writer is not affected. |
| `src/io/dxf/writer/section_writer.rs` | **S5.** New `orphan_dimension_blocks`: an anonymous dimension block (`*D…`) that no DIMENSION, INSERT or TABLE references is left out of the DXF, with its BLOCK_RECORD entry (the table count follows), its BLOCK/ENDBLK and entities, and the extension dictionaries of the record and of those entities with their contents. DWG saves are unchanged. | AutoCAD discards such blocks when it opens a DWG: its own DXFOUT of c001 has 4 208 BLOCK_RECORDs and none of its 29 orphan `*D` blocks. Read back from a DXF, AutoCAD keeps them, so c001 saved as DXF showed 29 more blocks and 269 more entities inside blocks than the DWG it came from. |

## T126 changes (G0 gate)

| File | Change | Why |
|---|---|---|
| `Cargo.toml` | Added the `[[test]]` target `awe_t126_regressions`. | `autotests = false`, see above. |
| `tests/awe_t126_regressions.rs` | New file. | Regression tests for the T126 fixes, on synthetic drawings built in code. |
| `src/io/dxf/writer/section_writer.rs` | **G1.** SORTENTSTABLE: every entry is written with its own sort handle (`331` entity, `5` sort key), as AutoCAD's DXFOUT writes it. Removed the upstream remapping of the sort keys to newly allocated handles. | A sort key is a draw-order key and is normally the handle of another entity. The new keys were larger than every entity handle, so every listed entity was drawn after every unlisted one. In c002 saved as DXF, a WIPEOUT inside a block (and three in model space) then covered lines it is drawn under in the source: AutoCAD's plot of the DXF lost three symbols and one short line (DWG saves were pixel-identical). |
| `src/io/dxf/writer/mod.rs` | **G1.** The DXF handle budget no longer counts one new handle per SORTENTSTABLE entry. | Plumbing for the fix above: no handle is allocated for them any more. |
| `src/io/dxf/writer/section_writer.rs` | **G3.** The dynamic-block purge preventer (`ACDB_DYNAMICBLOCKPURGEPREVENTER_VERSION`) is written to DXF as AutoCAD's DXFOUT writes it: reactors, owner, `100 AcDbDynamicBlockPurgePreventer` and `70` flags, never `340` (the DWG record may name a block; AutoCAD 2023 discards a DXF whose purge preventer carries 340, which is presumably why upstream dropped the object). It is no longer excluded from the valid handles, so its dictionary entry (`AcDbDynamicBlockRoundTripPurgePreventer`) is written too. | Upstream dropped the object and its dictionary entry from every DXF. Every dynamic block definition holds one (c001: 11, c002: 2), so a DXF save lost them, against the rule that objects AWE does not interpret survive a save. AutoCAD opened the DXF without them, so this is data preservation, not a refusal cause; the DWG writer keeps them. |
| `src/io/dxf/writer/section_writer.rs` | **G4.** The DXF side of S4: a MENTALRAYRENDERSETTINGS of a drawing read from a pre-R2013 DWG is written to DXF AC1027+ with its stored class version unchanged (new field `document_dwg_source_version`, set in `build_valid_handles`). | Same cause as S4 in the DXF writer, which also added one for AC1027+. c001 (AC1018) saved as DXF 2018 wrote 3 where AutoCAD's own DXFOUT 2018 of the drawing writes 2; AutoCAD 2023 then read the record with the newer field set ("in MENTALRAYRENDERSETTINGS: expected group code 290") and discarded the whole DXF. T72 had checked DXF only at the source version (AC1018), where no upgrade happens. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/writer/section_writer/associative.rs`, `src/io/dwg/dwg_stream_writers/object_writer/associative.rs` | **G5.** The DXF side of S3: for DXF AC1027+ the writer builds S3's `AssocUpgrade` (its fields are now `pub(crate)`) and writes an upgraded action at class version 2 with the body's parameters and values, its network at class version 2 with an empty owned-action list, the body at version 2 without the `AcDbAssocParamBasedActionBody` subclass, its parameters owned by the action and flagged `is_r2013 = 1` (other parameters keep their flag, as in S3). | The DXF writer still wrote the pre-R2013 layout into an AC1027+ file. c001 (two associative rectangular arrays, AC1018) saved as DXF 2018 was refused by AutoCAD 2023 ("Invalid or incomplete DXF input -- drawing discarded", ErrorStatus 53) after G4; AutoCAD's own DXFOUT 2018 of c001 holds exactly the layout above (compared record by record). DXF at the source version keeps the old layout. |

## T140 changes (G0 gate, V1 and V3)

| File | Change | Why |
|---|---|---|
| `Cargo.toml` | Added the `[[test]]` target `awe_t140_regressions`. | `autotests = false`, see above. |
| `tests/awe_t140_regressions.rs` | New file. | Regression tests for V1 and V3, on synthetic drawings built in code. |
| `src/io/attribute_lock.rs` (new), `src/io/mod.rs` | **V1.** `recover`: for a drawing read from a pre-R2007 file, set `lock_position` of every ATTDEF and ATTRIB that carries `AcDbAttr` EED whose second `1070` is non-zero. `prepare_for_save`: for an R2007+ target, drop that EED (the record carries the flag); for an earlier target, make it agree with `lock_position` (add `1070 0, 1070 1` to a locked attribute that lacks it, registering the `AcDbAttr` APPID if needed; remove it from an unlocked one). Attributes that already agree are untouched. | Before R2007 the lock position has no field in the ATTDEF/ATTRIB record; AutoCAD keeps it in that EED on each locked attribute (checked with AutoCAD 2023 on a drawing AWE made, including an ATTRIB unlocked under a locked ATTDEF) and its R2007+ save drops the EED. Upstream read every pre-R2007 attribute as unlocked and wrote 0 to R2007+. c001 (AC1018, 91 locked ATTDEF and 691 locked ATTRIB) saved to 2007/2013/2018: AutoCAD re-aligned the formerly locked attributes on load, so centred title-block values moved. |
| `src/io/dwg/dwg_reader.rs`, `src/io/dxf/reader.rs` | **V1.** Call `attribute_lock::recover` after reading a pre-R2007 DWG or DXF. | See above. |
| `src/io/dwg/dwg_writer.rs`, `src/io/dxf/writer/mod.rs` | **V1.** Call `attribute_lock::prepare_for_save` on the output copy, at the target version (DXF: before the table-handle pass, which numbers a newly registered APPID; there a verbatim DWG EED block counts as absent, as the DXF writer writes decoded records only). | See above. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | **V3.** A clockwise circular-arc edge of a HATCH boundary is written to and read from DXF groups 50/51 with its angles unchanged. Removed upstream's "360 minus each" conversion in the writer and in both DXF readers of the edge. | AutoCAD stores a clockwise edge's angles mirrored, and stores the same numbers in DWG and DXF (c001: AutoCAD's DXFOUT holds the values that DWG holds). The model keeps the stored values: the DWG reader and writer copy them, and `transform.rs` treats them as mirrored. The DXF writer mirrored them once more, so AutoCAD drew the complement of the arc: c001 saved as DXF had a 352° arc in a hatch boundary where the DWG has a 7.6° one (V3: 65 extra px in the Model plot). Upstream's `explode/hatch.rs` still reads the angles as geometric; not changed here. |
| `tests/hatch_clockwise_arc_issue_159.rs` | **V3.** Two upstream tests now give the model values in the stored convention (a clockwise 90°→270° arc is 270, 90 in the model, as in the file); the expected file contents are unchanged. | They encoded the conversion removed above. |

## T157c changes (BLOCK, PURGE, LAYDEL, LAYMRG on DWG)

| File | Change | Why |
|---|---|---|
| `src/document.rs`, `src/lib.rs` | New `RecordSideData` and `CadDocument::take_record_side_data` / `put_record_side_data`: move out (and back) what the DWG reader keeps beside a table record or block record, keyed by its handle (verbatim EED, extension dictionary link, reactors, structured XDATA, original block member list). New read-only helpers `has_record_reactors` and `original_block_members`. No existing behaviour changes. | AWE CAD removes unused layers, linetypes, text styles, dimension styles and block records (PURGE, LAYDEL, LAYMRG) and must restore them exactly when the user undoes after a save. The side maps are `pub(crate)`, so without these calls a removed record left stale entries keyed by its handle (its extension dictionary link and EED would reach the writer) and a restored record lost them. |

## T213 changes (DXFOUT, SAVEAS to DXF)

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` | **D1.** The VERTEX of a 3D POLYLINE writes its parent's layer as code 8 when the vertex has no layer name of its own. | A 3D polyline read from DWG keeps the vertex layer empty (the DWG vertex refers to the parent's layer by handle). The DXF writer wrote an empty code 8 and AutoCAD refused to open the file ("Bad entity layer" at VERTEX); found by acad-compare T207 (`DXFOUT.prompts`, `SAVEAS.prompts`). |
| `src/io/dxf/writer/section_writer.rs` | **D1 (T218, extends T213).** The VERTEX records of a POLYFACE MESH (vertices and face records) and of a POLYGON MESH write the parent POLYLINE's layer as code 8 when the vertex has no layer name of its own. | Same cause as the 3D polyline: DWG vertices refer to the parent's layer by handle, the DXF writer wrote an empty code 8 ("Bad entity layer"); found by acad-compare T214 (`DXFOUT`, `SAVEAS` on drawings with meshes). Test: `crates/awe-dwg/tests/roundtrip.rs` `dxf_mesh_vertices_take_the_parent_layer`. |
| `src/io/dxf/writer/section_writer.rs` | **D1 (T218, round 3).** Every VERTEX (3D polyline, polyface mesh vertex and face record, polygon mesh) writes the parent POLYLINE's layer as code 8, whatever layer the vertex carries. | Vertices read from DWG come back with layer `0`, not empty, so the T213 "empty only" rule still wrote `0`; AutoCAD AUDIT reported 9 errors `AcDbPolygonMeshVertex layer != owner's` (acad-compare T219). AutoCAD requires a vertex to share its owner's layer. Test: `crates/awe-dwg/tests/roundtrip.rs` `dxf_mesh_vertices_take_the_parent_layer` (vertex given a different layer). |

## T244 changes (REGION written as an ACIS sheet body)

Comments carry `AWE (T244/R1)`. Written from the public SAT format and from
the public fixture `examples/entity_atlas_assets/region.sat` shipped with
upstream; no modeler vendor code or documentation was used.

| File | Change | Why |
|---|---|---|
| `src/entities/acis/sheet.rs` (new), `src/entities/acis/mod.rs` | **R1.** New module `sheet`: `SheetEdge` (straight line, elliptic or circular arc), `build_planar_sheet(normal, loops)` builds a planar sheet body (body → lump → shell → one `plane-surface` face written `forward double out` → outer loop and hole loops → coedges without partners → edges → vertices → points; straight curves bounded `F 0 F len`, ellipse curves `I I`), and `planar_sheet_area(doc)` measures such a body from its exact edges. The outer loop (largest area) is turned counter-clockwise and holes clockwise about the normal; arcs are normalised to start in `[0, 2π)`. Degenerate input (open loop, off-plane point, tilted arc, zero area, NaN) returns `None`. | Upstream only builds closed polyhedra (`build_planar_body`: one loop per face, no holes, no arcs), so a 2-D REGION made in AWE CAD (outer loop, holes, straight and arc edges) could not be saved to DWG. |
| `Cargo.toml` | Added the `[[test]]` target `awe_t244_regressions`. | `autotests = false`, see above. |
| `tests/awe_t244_regressions.rs` | New file. | Rectangle, circle, rectangle with a round hole, boundaries with counter-clockwise and clockwise arcs, an elliptic hole, large coordinates: topology and area before and after a DWG 2004 and 2018 round trip; bad input refused. Synthetic regions built in code. |

## T277 changes (REGION, 3DSOLID, BODY keep their ACIS data on save)

Comments carry `AWE T277`. Work corpus report E1b: drawings with REGIONs read
from a file and saved again by AWE CAD stopped the reference application right
after it loaded its modeler (`ErrorStatus 53`); AWE's own diff only showed the
wireframe anchor flag going from true to false. Based on the public DXF/DWG
layout already implemented here and on observed behaviour; no modeler vendor
code or documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_reader.rs` | Attaching AcDs SAB blobs to REGION/3DSOLID/BODY/SURFACE (record-table, handle-list and positional paths) keeps the entity's verbatim `raw_record` (`acds_apply_keep_raw`, `entities_mut_keep_raw`). An anchor stored by the file is no longer replaced by the body centre when it is the origin. | The blob lives outside the entity record, so the record bytes still describe the entity exactly. Upstream went through `get_entity_mut`, which dropped them, so every R2013+ modeler entity was re-encoded on save. |
| `src/io/dwg/dwg_document_builder.rs` | REGION, 3DSOLID, BODY: `point_of_reference` is the stored wireframe anchor whenever `point_present` is set, also at the origin. | So that a re-encoded record writes back the same anchor; upstream fell back to the geometry centre for an anchor at `(0,0,0)`. |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **Verbatim copy on R2013+.** An untouched REGION, 3DSOLID or BODY whose `has_ds_data` still matches the body the writer emits is copied verbatim on the same version, like other entities, and its SAB body is queued for the AcDs section (`queue_raw_entity_sab`). SURFACE keeps upstream's behaviour. | Upstream excluded every R2013+ modeler entity from the verbatim path, so an unchanged REGION was re-encoded and lost bits of its record. |
| same file | **Cache kept on R2013+.** `write_acis_empty` writes the anchor point, wires and silhouettes of a cache read from a DWG record (`wireframe_data_present`, `wireframe_point_present`); bodies without such a cache (built in code, DXF) still get no cache. The same writer serves SURFACE records, which now keep their read cache too. Silhouette writing shared in `write_silhouettes`. | Upstream always wrote `point_present = 0` and empty wire/silhouette lists on R2013+ (E1b: `wireframe_point_present` true → false). It did so because an application-built anchor makes the reference application reject the drawing; a cache from the file is not application-built. |
| same file | **SAT stays SAT in R2004.** `write_acis_data_impl` converts SAT text to SAB only from R2007 on, or for a body built by this library (product id `acadrust`, e.g. T244 sheets). A foreign SAT body saved to R2004 is written as encrypted SAT (modeler version 1). | R2004 stores file bodies as encrypted SAT; re-encoding foreign geometry through this library's SAT→SAB converter is a lossy rewrite. Library-built bodies keep the SAB path that acad-compare T249 accepted in AC1018. |
| `Cargo.toml` | Added the `[[test]]` target `awe_t277_regressions`. | `autotests = false`, see above. |
| `tests/awe_t277_regressions.rs` | New file. | Re-encoded REGION/3DSOLID/BODY keep anchor (also at the origin), wires and silhouettes on AC1018–AC1032; bodies built in code get no AcDs cache; untouched records copied byte for byte on a second save; SAB bytes unchanged across every version change; foreign SAT stays SAT in AC1018, SAT goes to SAB from AC1021 and for library-built bodies. Synthetic bodies built in code. |

## T273 changes (entities kept on open and save)

Comments carry `AWE (T273/<id>)`. IDs refer to `docs/qa/roundtrip-fidelity.md`
§2 (R1, R4, R11) and `docs/qa/work-corpus-report.md` E5 in the AWE CAD
repository. Behaviour was taken from AutoCAD-written public fixtures
(`tests/fixtures/acad/`), no vendor code or documentation.

| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **R1.** An R2013+ fit-point SPLINE keeps the closed bit (4) of `flags1` as read; the bit is synthesized only for a spline without a DWG flag word. | A legacy closed fit spline (pre-R2013 record, or AutoCAD's own R2018 copy, `flags1` = 9) repeats its first fit point; with bit 4 AutoCAD read it as periodic, dropped the tangents and fit points and recomputed the control points (shape changed on 2004 → 2018). |
| `src/entities/polyline.rs`, `src/entities/polyline3d.rs`, `src/entities/polygon_mesh.rs`, `src/entities/polyface_mesh.rs`, `src/entities/insert.rs` | **R4, R11.** New fields `Vertex2D::handle` and `seqend: Option<Box<Seqend>>` on POLYLINE 2D/3D, polygon mesh, polyface mesh and INSERT (serde default). | Carry the VERTEX handle and the SEQEND record (handle and common entity data) from read to write. |
| `src/io/dwg/dwg_document_builder.rs` | **R4, R11.** Keep the VERTEX 2D handle and every SEQEND's common entity data and attach them to the parent. | The builder kept only the SEQEND handle (and only for polyface and INSERT). |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **R4.** New `child_handle`: VERTEX and SEQEND records reuse the handle they were read with unless it is null, already taken in the same record set, already written, or names another entity or object; those get a new handle. **R11.** New `write_seqend_record`: a SEQEND read from the file is written with its own layer, color, linetype, lineweight, linetype scale, EED. **E5.** VERTEX records (2D, 3D, polygon mesh) carry the parent POLYLINE's linetype. | Every save gave all VERTEX/SEQEND records new handles and reset SEQEND properties; AutoCAD AUDIT reported `AcDb2dVertex: linetype != owner's`. |
| `src/entities/insert.rs` | **R4.** `detach_exploded_identity` clears child VERTEX/SEQEND identities of a cloned polyline or mesh. | A clone must not carry its source's child handles. |
| `tests/raw_all_compound.rs` | **R4.** Compare 2D vertices without their handle. | A vertex built in memory has no handle; one read back has its record's. |

## T275 changes (saving to another DWG version)

Comments carry `AWE (T275/E2)` or `AWE (T275/E1a)`. The IDs refer to
`docs/qa/work-corpus-report.md` §4 (E1a, E2) and `docs/qa/roundtrip-fidelity.md`
(R10) in the AWE CAD repository. Written from the public DWG/DXF structure and
from behaviour observed on AWE's own test drawings; no CAD vendor code or
documentation was used.

| `src/io/dwg/raw_proxy.rs` (new), `src/io/dwg/mod.rs`, `src/lib.rs` | **E2.** `CadDocument::custom_object_saves(target)` reports, for every custom object kept as source bytes (`ObjectType::Unknown` with DWG bytes, `ObjectType::Arch`), what a save to `target` does with it: `Verbatim` (same version), `Proxy`, or `Dropped(reason)` (no class entry, unreadable record, R2007+ string-stream data in a pre-R2007 target, R12 target). Exported: `CustomObjectSave`, `CustomObjectDropReason`, `CustomObjectReport`. | A host needs to warn before saving. |
| `src/io/dwg/dwg_stream_writers/object_writer/raw_proxy.rs` (new), `object_writer/mod.rs`, `object_writer/objects.rs` | **E2.** A custom object whose bytes come from another version is written as an `ACAD_PROXY_OBJECT`: the common header (handle, owner, reactors, extension dictionary, EED re-encoded for the target string encoding) is written for the target; the class data bits, R2007+ string-stream bits and object references are copied unchanged, and the proxy names the class (its number in the written class table) and the data format it was filed in (AuxHeader version number of the source, source maintenance release). `is_writable_object` keeps dictionary entries of such objects. `object_class_names` names the class of these objects and of proxy objects, so a pre-R2013 save keeps their class entries. `write_proxy_object` is split into the common header and `write_proxy_object_fields`, which resolves the class number by name when the save changes version. | 118 of 587 real drawings (T272, E2) and a 2004 drawing with a DATATABLE (R10) could not be saved as 2018: the writer refused any object whose bytes came from another version ("compatible raw DWG data is required"). A CAD host keeps such objects as proxies in their original format. |
| `src/io/dwg/dwg_writer.rs` | **E2.** `validate_unknown_records` no longer refuses custom/Arch objects whose bytes come from another version (it still refuses objects without DWG bytes and R12 targets); Arch bodies are validated only for their own version. | See above. |
| `src/document.rs` | **E2.** `has_version_locked_data` counts only the custom objects a save has to leave out, not those kept as proxies. | A proxy keeps the data. |
| `src/io/dwg/dwg_writer.rs` | **E1a.** New `prepare_pre_r2000_upgrade`, run before every DWG write: a drawing read from R13/R14 and saved as R2000+ gets, on the output copy, an empty `ACAD_PLOTSETTINGS`, `ACAD_PLOTSTYLENAME` (dictionary with default `Normal` placeholder) as the plot style of every layer that has none, a layout (`Layout1`…) for every paper-space record without one (limits, extents and base point from the header), and the `ACDBDICTIONARYWDFLT`, `ACDBPLACEHOLDER` and `LAYOUT` class entries. | All 7 R14 drawings of the T272 corpus saved as 2018 were refused by the reference CAD application, and RECOVER crashed. The R14 format has none of these objects; the reader only adds the model layout, so the 2018 file had a paper space without a layout and layers without a plot style. |
| `Cargo.toml` | Added the `[[test]]` target `awe_t275_regressions`. | `autotests = false`. |
| `tests/awe_t275_regressions.rs` | New file. | A custom class object saved 2004 → 2018 (proxy, class, data format, class data, references), then again to 2004/2000/2018; same-version save keeps the bytes; no class entry → reported and left out; the public DATATABLE fixture with a cell type that has no codec (R10) saved 2004 → 2018 as a proxy, and 2018 → 2004 left out because of its string stream; an R14 drawing stripped to what R14 has, saved as 2000/2004/2018 (layout, plot styles, plot settings, classes) and as R14 (unchanged). |


## T276 changes (DWG liveness and owners, mild damage, recover)

Comments carry `AWE (T276)`. The IDs E1c, E3, E4, E8 refer to
`docs/qa/work-corpus-report.md` §4 in the AWE CAD repository. Liveness follows
AutoCAD's observable behaviour on those drawings: a record is live when its
table control or a block record's entity list names it.

| `src/io/dwg/liveness.rs` (new), `src/io/dwg/mod.rs` | Reads the entry list of every table control; decides which parsed table records no control lists (only for a control that lists at least one parsed record, and never hiding a required name such as layer `0` unless a listed twin exists); parks a live record while an unlisted twin of the same name is imported; copies the source bytes of an unreadable record. Unit and round-trip tests. | E3: AWE wrote DIMSTYLE/STYLE records AutoCAD does not list back into their control (DIMSTYLE +1 in 102 drawings). |
| `src/document.rs`, `src/document/semantic_inventory.rs` | New field `unlisted_records` with `is_unlisted_record`, `unlisted_records`, `mark_unlisted_record`; the handle allocator covers it. | Records the source holds without listing them are kept (no data loss) but stay out of every list. |
| `src/io/dwg/dwg_document_builder.rs` | Pass 1 records control lists, imports unlisted table records after the live ones, and block-name dedupe keeps the shared name on the listed twin. Block membership (`rebuild_block_membership_with_lists`): an entity no list names is unlisted when its owner's list is complete (R2004+ owned list, R13-R2000 chain that reaches its last entity) or its owner is not a block record; it is no longer added to the owner's list nor dropped. Table records that fail to decode are classified after the pass. Strict reads keep any non-entity custom object whose framing and common data are valid. | E3 (INSERT +1 in model space), E4 (entities lost on a same-version save), E8 (strict reads failing on records AutoCAD never uses). |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | Table and block controls leave unlisted records out of their lists; `write_block_entities` writes unlisted entities after the listed ones, unlinked and outside the block header list, and unlisted entities of missing owners at the end; unreadable unlisted table records are re-emitted verbatim on a same-version save. | E3, E4, E8. |
| `src/io/dwg/dwg_reader.rs` | The strict-read error message skips the warnings of kept records. | E8. |
| `src/io/recover.rs`, `src/audit.rs` | After the recover repair, a block record an INSERT names but the drawing lacks (its BLOCK_HEADER was unreadable, the INSERT names `*U<handle>`) is recreated, under the lost handle when free, with its surviving markers, name and unlisted contents; new `RepairAction::RecreateMissingBlocks`. | E1c: the save wrote a null block pointer and AutoCAD refused the file. |
| `tests/issue134.rs` | A custom object that fails to decode no longer fails a strict read (kept as raw, `custom-object-preserved`); a damaged LAYER record the control does not list is a warning and survives a save. Broken common data still fails. | Behaviour changed by E8. |

## T290 changes (OLE2FRAME kept on save)

Comments carry `AWE (T290)`. R8 and R12 refer to `docs/qa/roundtrip-fidelity.md`
§2 in the AWE CAD repository. Written from the public DWG/DXF structure of
OLE2FRAME (flags BS, R2000+ mode BS, data length BL, data, R2000+ one byte) and
from synthetic drawings built in code; no CAD vendor code or documentation was
used, no customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/entities/ole2frame.rs` | **R8.** New fields `dwg_object_type: Option<i16>` (the record's first BS as read) and `source_payload: Option<Arc<Vec<u8>>>` (the OLE data bytes as read; serde skip). New `payload_bytes()`: the bytes as read while they still decode to the frame's current corners, envelope and storage, else `encoded_payload()`. New `dwg_object_type_code()`: the first BS as read while it still maps to `ole_object_type`. `decode_payload` is public. Unit tests `t290_*`. | Every rewrite of an OLE2FRAME re-encoded its data from the decoded form, which is not byte-exact: the corners of the DWG wrapper are matched with a tolerance and the two derived corners (with their own Z) are rebuilt from the stored ones, and the compound file is laid out anew. `ole_object_type` keeps only 1/2/3, so any other first BS was written back as 2. R8 (code 73 2 → 1 on a 2004 save of a customer drawing) was not reproduced on synthetic data; this removes the remaining ways the record changed. |
| `src/io/dwg/dwg_stream_readers/object_reader/entities.rs` | **R8.** `Ole2FrameData` carries the raw data bytes (`data`). | Plumbing for the builder. |
| `src/io/dwg/dwg_document_builder.rs` | **R8.** Keep `dwg_object_type` and `source_payload`; the source application is read from the bytes as stored (no re-encode on open). | See above. |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **R8.** `write_ole2frame` writes `dwg_object_type_code()` and `payload_bytes()`. Mode and the last byte (DXF 73, `lock_aspect`) were already written as read. | See above. |
| `src/io/dxf/reader/section_reader.rs`, `src/io/dxf/writer/section_writer.rs` | **R8.** The DXF reader keeps the 310 bytes as `source_payload`; the DXF writer writes `payload_bytes()`. | Same for DXF in and out. |
| `tests/ole2frame_dwg_roundtrip.rs` | **R8.** `t290_dwg_rewrite_keeps_record_fields_and_data_bytes`: AC1018 and AC1032, two write/read passes keep first BS 0, mode 2, DXF 73 = 2 and every data byte. | Regression test. |

R12 (ATTRIB with center/right/middle justification, code 10 changed on a
2004 → 2018 save): investigated, no code change. The ATTRIB/ATTDEF reader and
writer keep the insertion point (10) and alignment point (11) as read for every
version, and nothing in acadrust recomputes either point from font metrics. The
AWE CAD test `crates/awe-dwg/tests/it/fidelity_t290.rs` covers it.

## T295 changes (block member order)

Comments carry `AWE (T295)`.

| `src/document.rs` | New `CadDocument::set_original_block_members(handle, members)` replaces the member list the reader kept for a block record (does nothing when none was kept). | The DWG writer keeps that original order when it matches the live members, so attribute definitions reordered by AWE's block attribute manager were saved in their old order (AutoCAD read the old prompt order). |
| `src/io/dwg/dwg_stream_readers/object_reader/entities.rs`, `src/io/dwg/dwg_document_builder.rs` | `read_insert` reads the R2004+ owned ATTRIB count (`InsertData::owned_count`); the builder reads the owned ATTRIB handles of INSERT/MINSERT and attaches ATTRIBs in that order (R13–R2000: next-entity chain) through new `order_pending_attributes`; ATTRIBs the list does not name keep handle order after the named ones. | The ATTRIBs were attached in handle order, so an ATTRIB added later (attribute sync after a reorder) was read at the end although the file listed it in place; the skipped count also misaligned the MINSERT array data of an R2004+ MINSERT with attributes. |

## T293 changes (R2013+ drawing saved to an older DWG version)

Comments carry `AWE (T293)`. The ID E1-down refers to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Written from the
public DXF group codes the reference CAD application writes for the same
drawing as 2018 and as 2004 (observed behaviour only); no CAD vendor code or
documentation was used.

| `src/io/dwg/assoc_downgrade.rs` (new), `src/io/dwg/mod.rs`, `src/io/dwg/dwg_writer.rs` | **E1-down.** New `prepare_for_save`, run before every R13–R2010 DWG write whose target is not the version the drawing was read from: the reverse of T72/S3. Every associative action (and the action part of every network, variable and constraint group) at class version 2 is written at class version 1; its owned parameters and value parameters move to its empty parameter-based action body (array, array modify, surface, smart centre; annotation only before R2010), whose action-body version goes from 2 to 1; the moved parameters are owned by the body; every action parameter is written with the R2013 flag 0; a network with an empty old owned-action list lists the actions it references. An action whose parameters have no free parameter body is left as read. Evaluation status is not touched. Unit tests in the module. | An R2013+ drawing with an associative array saved as 2004 kept the R2013 layout: actions at class version 2 owning the parameters, empty bodies, parameters flagged R2013 in a file without their version field. The reference application refused the file (`ErrorStatus=53`) and its RECOVER crashed (corpus G0 `c028`, `c027`, `c020`, `c015`). |
| `src/io/dwg/dwg_writer.rs` | **E1-down.** `prepare_legacy_classes` keeps the class an array action body names as its parameter block (`AcDbAssocArrayPathParameters`, `…RectangularParameters`, `…PolarParameters`, `…ModifyParameters`), looked up by C++ class name in the source table. | The body names that class inside its record; no object of the class exists, so the legacy class table dropped it. The reference application keeps it in its own 2004 save. |
| `src/io/dwg/dwg_writer.rs` | **E1-down.** `prepare_legacy_classes` keeps the class of a proxy object whose subclass text names no class in the table (R2018 sources write e.g. `cn:AcDbRapidRTRenderSettings`), found by the proxy's class number in the source table, and gives the proxy that class's number in the new table. | The legacy class table dropped the class and the proxy kept its old number, which named another class or none; the reference application refused the 2004 file (corpus G0 `c010`, six RAPIDRTRENDERSETTINGS proxies). |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **E1-down.** `write_proxy_object_fields`: on a pre-R2007 target, the string bits of a proxy read from R2007+ (written inline after its data) are followed by their size in bits (one 16-bit little-endian word below 0x8000, else the R2007 flag words, as `set_position_by_flag`) and a set bit. | Observed in the reference application's own 2004 save of `c010`: each proxy record holds data + strings + exactly these 17 bits (size = string bit count, then 1). AWE wrote data + strings only. |

## T292 changes (same-version save keeps DGN line styles)

Comments carry `AWE (T292)`. The ID E1-same refers to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Found by observing
which records the reference CAD application refuses when AWE writes them back
(AWE's `ACADRUST_RAW_ALL`/`ACADRUST_RAW_EXCLUDE` bisection aid on copies of the
corpus drawings); no CAD vendor code or documentation was used.

| `src/objects/dgn_linestyle.rs`, `src/objects/mod.rs` | New `is_dgn_line_style_object_name` (`LSDEFINITION`, `LSSYMBOLCOMPONENT`, `LSCOMPOUNDCOMPONENT`, `LSSTROKEPATTERNCOMPONENT`, `LSPOINTCOMPONENT`, `LSINTERNALCOMPONENT`), exported. | Shared by reader and writer. |
| `src/io/dwg/dwg_document_builder.rs` | The DWG reader keeps the source bytes of DGN line-style records, as it does for dynamic-block and associative records, so they enter `original_objects`. | **E1-same.** The model covers only part of these records: an `LSDEFINITION` decodes to values the file never held (unit scale ~1e-288, null root component). Re-encoding the 20–21 `LSDEFINITION` records alone made the reference CAD application refuse 11 of 82 corpus drawings saved back to their own version (AC1018/AC1021/AC1024, `ErrorStatus=53`); copying them verbatim makes all 11 open with no new AUDIT error. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | `write_object` copies an unchanged `DgnLineStyle` object (equal to its read-time snapshot, same extension dictionary) verbatim on a save to the version it was read from; an edited one is still written from the model. | See above. |
| `src/io/dwg/dwg_writer.rs` | Unit test `unchanged_dgn_line_style_keeps_source_bytes_without_hiding_edits`: an `LSDEFINITION` whose record holds 64 bits the model does not read keeps them on a same-version save; an edit is written from the model. | Regression test. |

## T292b changes (same-version save of AC1015 drawings)

Comments carry `AWE (T292b)`. The ID E1-same refers to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Found by observing
which records the reference CAD application refuses: the AWE bisection aid
(`ACADRUST_RAW_ALL`/`ACADRUST_RAW_EXCLUDE`) on copies of two corpus drawings,
then same-length edits of single fields in copies of the source files (the
AC1015 object section is not compressed) to tell which field it rejects; no CAD
vendor code or documentation was used.

| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | AC1015 `write_viewport_entity` writes the VIEWPORT ENT HEADER handle as the VX record that points at the viewport (new `vx_record_for_viewport`, shared with the R13/R14 branch), NULL when none does; it was always NULL. | **E1-same.** AC1015 files keep VX records for the viewports of the last active layout and those viewports point back at their record. With the back link NULL and a layout current, the reference CAD application aborts on open (`INTERNAL ERROR: VPORT 31`). Setting only that handle to NULL in an otherwise untouched source file reproduces the abort; clearing the status grid bits or dropping the null frozen-layer handles (the other differences of the re-encoded record) does not. |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | Encrypted SAT text (REGION, 3DSOLID, BODY, modeler blocks) is written as BL-sized blocks of at most 4096 bytes (`write_sat_blocks`, `SAT_BLOCK_SIZE`), then BL(0); it was one block. | **E1-same.** Files the reference CAD application writes split the text at 4096 bytes. A source file whose 65 REGION bodies (10–90 KB of SAT each) are rewritten as one block each, nothing else changed, is refused (`ErrorStatus=53`); re-splitting at 4096 gives back the source bytes. The reader already joins any number of blocks. |

## T304 changes (block end on an unlisted entity, DIMSTYLE table list)

Comments carry `AWE (T304)`. The IDs R15 and R19 refer to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Found by comparing
the DXF the reference CAD application writes for corpus G0 drawings with the
DXF it writes for AWE's save of the same drawing (observed behaviour only); no
CAD vendor code or documentation was used.

| Files | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_document_builder.rs` | The marker post-pass keeps a block record's ENDBLK handle when it names an entity that no block lists (T276 unlisted) and whose owner is that record; it is no longer given a new handle. | **R19.** Corpus `c009`: the `*Model_Space` record's ENDBLK handle names an INSERT that the record does not list. The reference application shows that INSERT in the ENDBLK place of the BLOCKS section. With a new ENDBLK handle nothing pointed at the INSERT any more, and the application dropped it from AWE's save (same version, 2018 and 2004). |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | `write_block_end` writes no ENDBLK when the record's ENDBLK handle is an unlisted, already written entity other than an ENDBLK: the header keeps pointing at that entity. | **R19.** See above; it also avoids an ENDBLK under the same handle as the entity. |
| `src/document.rs`, `src/document/semantic_inventory.rs` | New `CadDocument::dimstyle_control_lists` (source hard-pointer list and entries of DIMSTYLE_CONTROL) and `source_dimstyle_control_list()`. | **R15.** Holds the list as read. |
| `src/io/dwg/dwg_document_builder.rs` | `read_dimstyle_control_lists` decodes the R2000+ DIMSTYLE_CONTROL a second time (like the T276 liveness pass) and keeps its hard-pointer list. | **R15.** Files of the reference application list a subset of the styles there, in an order of their own (every corpus G0 drawing with more than a few styles, and AWE's own fixtures: 5 of 6 styles in `dims`). T274 wrote every style in handle order, so the TABLE's 71/340 differed after every save. |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | `write_dimstyle_control` writes the source list (styles no longer present left out), then the styles the source did not have; a drawing not read from an R2000+ DWG still lists every style. `write_dimstyle_control_body` takes the list apart from the entries. | **R15.** A style created in the reference application joins the list (fixture `dims`). |

## T305 changes (ACAD_TABLE saved to a pre-R2010 DWG version)

Comments carry `AWE (T305)`. The ID E1-down refers to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Found by observing
which drawings the reference CAD application refuses: variants of a copy of
corpus drawing c012 reduced to its one table, built and saved by that
application from its own DXF output with parts removed, then saved as 2004 by
AWE; the fix follows the public DXF group codes that application writes for
the same table as 2018 and as 2004 (observed behaviour only). No CAD vendor
code or documentation was used.

| File | Change | Why |
| `src/entities/table.rs` | **E1-down.** New `TableCell::legacy_layout(row, column)`, the inverse of `binary_layout`: a cell whose style override word is in the R2010+ `CellStylePropertyFlags` bits gets a flat (pre-R2010) override style: alignment `0x01`, fill `0x02`/`0x04`, content colour `0x08`, text style `0x10`, text height `0x20`, border colour and line weight `0x40`–`0x2000`, each value taken from the content format first, then the cell, row and column styles. New `TableCell::legacy_layout_loses` and `Table::legacy_layout_losses` count the cells whose R2010+ data the flat cell cannot hold (several contents, a field, margins, spacing, rotation, layout). | A table read from an R2010+ file keeps the R2010+ override word (c012: `0x63C10` = alignment, four margins, two spacings). Written unchanged into the flat cell those bits name text style and border overrides and reach past `0x2000`; the reference application refuses the 2004 file (`ErrorStatus=53`). Its own 2004 save of the same table writes `0x21` (alignment and text height from the content) and `0x20` for a merged cell with no content (the row's text height). |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | **E1-down.** `write_table` (pre-R2010 branch) writes every cell through new `legacy_table_cell`: `legacy_layout` with the row and column styles, and a field cell read from the R2010+ layout gets the cached text of its FIELD (new `legacy_field_text`: the value, or a `_text` field's code with each `%<\_FldIdx n>%` replaced by child `n`'s value). `write_table_cell_data` drops override bits above `0x2000` before R2007. | Same. The R2010+ field content points at a FIELD its TABLECONTENT owns; the flat cell held an empty string. Bits above `0x2000` carry no data in this writer; a cell read from an R2018 DXF has `0x40000` set (`0x40021`) where the reference application's 2004 save writes `0x21`. |

## T317 changes (AC1018 maintenance release, OLE2FRAME DXF 73)

Comments carry `AWE (T317)`. R8 refers to `docs/qa/roundtrip-fidelity.md` in
the AWE CAD repository. Found by observing the reference CAD application on a
copy of corpus drawing c001: the OLE2FRAME records AWE wrote on a 2004 save
were byte-identical to the source records (last byte 2), yet the application
reported DXF 73 = 1 for them; patching only the file-header maintenance byte
(offset 0x0B) of AWE's file to the value every AC1018 drawing written by that
application carries (104) made it report 2. No CAD vendor code or
documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_writers/aux_header_writer.rs` | **R8.** `dwg_maintenance_version(AC1018)` is 104 (0x68) instead of 0. The AC18 writer uses it for the file-header bytes 0x0B and 0x12 and the AuxHeader maintenance fields; the R2010+ section extra RL is not gated on it for AC1018. Unit test `t317_ac1018_maintenance_version_matches_autocad`. | With 0 the application reads the last byte of every OLE2FRAME of an AWE 2004 save in an older encoding (2 → 1, R8 on 17 corpus drawings, all with a 2004 target). Every AC1018 drawing in the corpus and the fixtures (48 files, four application releases) has 104 there. |

R12 (ATTRIB code 10 after a 2004 → 2018 save) needs no acadrust change: the
source 2004 records already hold the code 10 AWE writes to 2018. The
application recomputes code 10 from code 11 when it opens a 2004 drawing whose
attribute text style names a missing font, and does not when it opens a 2018
drawing. The AWE CAD test `crates/awe-dwg/tests/it/fidelity_t317.rs` covers it.

## T318 changes (DGN line-style components of R2000/R2004 drawings; 2004 saves that AUDIT flags)

Comments carry `AWE (T318)`. The IDs E4 and E6 refer to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. E4 was found by
reading the object records of a copy of corpus drawing c048 (AC1018) with a
small bit reader written for the task (framing as acadrust's own reader) and
checking that every field ends exactly where the record's handle stream
begins. E6 was found by comparing, record by record with the same reader, the
2004 file AWE writes for copies of corpus drawings c003, c079 and c081 with
the 2004 file the reference CAD application saves from the same source, and
reading that application's AUDIT report on each (observed behaviour only). No
CAD vendor code or documentation was used.

| `src/io/dwg/dwg_stream_readers/object_reader/dgn_linestyle.rs` | **E4.** A `LS*COMPONENT` record is read as version (BL), component type (BL), description (TV), uid, then the component fields; it used to read the description first. The type in the record must match the class (`component_type_of_class`), else the record is not decoded. `LSDEFINITION` is unchanged. | From R2007 the description is in the string stream, so the order did not show. In R2000/R2004 it is inline after the two numbers: reading it first shifted every field, `from_code` rejected the type, and **no** component of an AC1018 drawing decoded (c048: 942 of 958 dropped, the other 16 kept raw after a read error). With the new order 956 of 958 c048 records end exactly at their handle stream. |
| `src/io/dwg/dwg_document_builder.rs` | **E4.** A DGN line-style record that does not decode invalidates the reader, so it takes the decode-failure path and is kept as raw bytes (`Unknown`, a proxy on another version) instead of being dropped. | The dropped `LSSYMBOLCOMPONENT` records were the only references to their anonymous blocks (`*A…`, one per symbol, 52 in c048). The saved file still held the blocks, but nothing pointed at them and the reference CAD application discarded them on open (52 BLOCK_RECORD, BLOCK/ENDBLK, 404 LINE lost on every save target of 10 corpus drawings), and the `ACAD_DGNLINESTYLECOMP` dictionary lost 942 entries. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **E4.** `write_dgn_line_style_object` writes a component's version and type before its description, matching the reader. | Same order on an R2000/R2004 target; no change from R2007, where the description goes to the string stream. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **E6.** New `native_type_for_proxy`: on a save to another pre-R2007 version, a proxy object whose data is binary, has no string-stream part and is in the target's own object format (`dwg_version` = `proxy_data_format(target)`, 25 for 2004), and whose class is in the table under the name its subclass text gives (`cn:` + C++ class name, or the DXF name), is written as an object of that class: common data with the class number, the proxy data, the proxy's handles. `proxy_class_id` factors out the class-number lookup `write_proxy_object_fields` already did. | c079 (AC1021) and c081 (AC1024) keep section/detail view styles, scales, a cell style map and an MLeader style as proxies `cn:AcDb…` with format-25 data. The reference application turns them back into objects on open and, saving as 2004, writes them as objects of their class whose data bits equal the proxy data (checked bit by bit on c081), with the proxy's handles. AWE wrote proxies; the application kept them as proxies and AUDIT reported `ACAD_SECTIONVIEWSTYLE`/`ACAD_DETAILVIEWSTYLE` (`Metric50`, `Imperial24` `eNotThatKindOfClass`). |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **E6.** `is_writable_object`: a `VisualStyle` is writable on every target from R2004 (it was only from R2007 or to the source version). | The writer already wrote the visual styles to 2004 in the pre-R2010 layout (each c003 record equals the reference application's 2004 record but for the string terminator), yet the `ACAD_VISUALSTYLE` dictionary left them out and was written empty. The application then rebuilt its default styles under new handles, and a paper-space viewport whose round-trip record named its style failed AUDIT ("Paperspace Viewport Visual Style Not Valid": c003 viewport `DECD10`, c081 `14AE0`). |

## T319 changes (DWG saved to another version: DGN line styles, render settings, edge subentity ids)

Comments carry `AWE (T319)`. The ID E1 refers to
`docs/qa/roundtrip-fidelity.md` in the AWE CAD repository. Found by observing
which drawings the reference CAD application refuses when AWE saves them to
another version: variants of copies of corpus drawings reduced by that
application (erase, purge, delete one dictionary or object), saved back to their
own version and then by AWE; and by comparing, record by record, the object
section of AWE's save with the reference application's own save of the same
drawing to the same version (a small reader of the file structure written for
the analysis, following this crate's reader). No CAD vendor code or

| `src/io/dwg/dwg_stream_readers/object_reader/dgn_linestyle.rs` | **E1.** An `LSDEFINITION` is read in the layout the reference application writes: BL version, BL style number, BD unit definition, BL units type, BD unit scale, five flags (continuous, element, physical, scale independent, snappable), TV description, 16-byte UID, H root component (components: T318). In a stroke pattern the phase mode is a BL right after the iteration limit (it was read as two bits after the phases). | The description stands right before the UID, not first. Before R2007 it is inline, so reading it first put every later field off (a unit scale of ~1e-288); R2007+ keeps it in the string stream, so a save within that family reproduced the bits, but a 2004 save put it first. Observed on the reference application's 2004, 2010 and 2018 saves of the same records (corpus G0 `c060`: 21 definitions and 958 components; with this layout and T318's component order every record decodes to its exact length, 979/979 in each version, including the two `DURCHGEHEND` strokes with phase mode 1 that T318 still found off). Phase mode 0 encodes as `10`, which the two-bit reading took for mode 2. AWE's 2018 and 2004 saves of `c006`, `c039`, `c049`, `c060` were refused (`ErrorStatus=53`). |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | **E1.** `write_dgn_line_style_object` (definition) and `write_dgn_stroke_pattern` write the same layout. New `write_dgn_line_style_description`, used for definitions and components: before R2007 the description is written with a terminating NUL counted in its length. | The reference application's 2004 records hold `DIVIDE2` as BS 8 and the bytes plus NUL (components likewise); R2007+ records hold it without one. |
| `src/io/dwg/dwg_writer.rs` | Unit test `unchanged_dgn_line_style_keeps_source_bytes_without_hiding_edits` builds its `LSDEFINITION` in the new field order. | Test data follows the layout. |
| `src/io/dwg/dwg_stream_writers/object_writer/class_object.rs` | **E1.** A MENTALRAYRENDERSETTINGS read from an R2013+ DWG and saved below R2013 is written with its stored class version (the model holds it one lower for R2013+ files). | AWE wrote 1 where the reference application writes 2 (its own 2004 copy of the same R2013 drawing, and the 2004 file of `c001`, T72/S4). That application refused AWE's 2004 save of corpus `c066`; a variant reduced to a few objects opened once only this object was deleted. |
| `src/io/dwg/dwg_stream_readers/object_reader/associative.rs` | **E1.** `read_persistent_subent`, text layout (before R2013): the class fields of a known subentity id class are read after the class name and before the compound flag, as in the compact R2013+ layout. | The reference application's R2007 and R2010 records of an `AcDbAssocEdgePersSubentId` hold BL 0 and the two vertex ids after the name, then the flag (its 2010 and 2018 saves of the same record agree bit for bit). The reader took the first bit of the BL for the flag and dropped the ids; saved to another version, the geometry dependencies of constrained polylines lost them and the reference application refused the drawing (corpus `c008`, reduced to one dynamic block with constraints; the same block read from its 2018 copy saved fine). |
| `src/io/dwg/dwg_stream_writers/object_writer/associative.rs` | **E1.** Before R2013 the subentity id's class fields are written after its class name. | Same. |

## T326 changes (DIMSTYLE table list: retained Standard default, R13/R14 sources)

Comments carry `AWE (T326)`. R15 refers to `docs/qa/roundtrip-fidelity.md` in
the AWE CAD repository. Found by comparing the DXF the reference CAD
application writes for corpus G0 drawings with the DXF it writes for AWE's save
of the same drawing (observed behaviour only); no CAD vendor code or
documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_document_builder.rs` | **R15.** New `drop_unsourced_standard_dimstyle`, called in the handle-collision repair before the DIMSTYLE collisions: a DWG read removes the `Standard` dimension style that `CadDocument::new()` seeded when the source has dimension styles but none named Standard. It stays when the source has no style, when a source DIMSTYLE record did not decode, when the header's current style is not a source style, or when a dimension, leader or tolerance still names Standard. | 14 corpus drawings (R2000–R2007, every style named otherwise) gained one DIMSTYLE on every save: the default, under a fresh handle (or `1B` when free), written as a record and appended to the control's 71/340 list. The reference application's own saves of the same drawings add no style. |
| `src/io/dwg/dwg_document_builder.rs` | **R15.** `read_dimstyle_control_lists` also reads an R13/R14 DIMSTYLE_CONTROL; it has no list, so the result is an empty list instead of `None`. | 4 corpus R14 drawings: the reference application saves them as 2004/2018 with TABLE 71 = 0 and no 340; AWE listed every style (`None` meant "list all"). Styles added after opening are still appended (T304). |
| `src/document.rs`, `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | Doc comments of `dimstyle_control_lists`, `source_dimstyle_control_list` and `write_dimstyle_control` follow. | — |

## T483 changes (associative arrays built by AWE; path-array curves before R2013)

Comments carry `AWE (T483)`. See `docs/design/array-assoc-t483.md` and
`docs/qa/array-assoc-t483.md` in the AWE CAD repository. Written from
black-box comparison of drawings the reference CAD application wrote itself
from public scripts (`tools/acad-compare/t483/*.scr`), saved as 2018, 2010 and
2004, and from its reaction (AUDIT, ARRAYEDIT) to files AWE wrote; no CAD
vendor code or documentation was used.

| File | Change | Why |
|---|---|---|
| `src/document.rs` | New public `persistent_reactors`, `add_persistent_reactor`, `remove_persistent_reactor`: read and edit the persistent reactors of an entity or of a symbol-table record / object (the reader's side list, which was crate-private). | An associative dependency attached to an object must be one of that object's reactors, block records included; AWE CAD now builds the dependencies of its own associative arrays and had no way to list them on a block record. |
| `src/io/dwg/assoc_downgrade.rs` | `prepare_for_save` no longer skips a save back to the version the drawing was read from: it then converts only the associative objects that carry no source version (added after the read), which are in the R2013+ layout. `Plan::build` takes the `new_only` flag. | An array network added to a drawing read from DWG 2004/2007/2010 and saved back to that version was written in the R2013+ layout (action at class version 2, parameters owned by the action) into a file that has no such layout. |
| `src/io/dwg/dwg_stream_readers/object_reader/associative.rs` | `read_edge_curve` takes the R2013 flag. An arc (curve type 11) or ellipse (17) of an `ACDBASSOCEDGEACTIONPARAM` has three or four reals before R2013 and one more from R2013; for an older file the missing real is added as 0.0, so the model holds one layout for every version. | The reader took four/five reals in every version. In a 2004/2007/2010 file it consumed two bits of the next field: a composite path stopped after its first arc (the rest was read as garbage and lost), a single arc or ellipse lost its end. Seen on the path arrays of `tests/fixtures/acad/arrays/arrays-path-t483-ac1024.dwg` (same drawing as `…-ac1032.dwg`; the two bit streams differ only by that real). |
| `src/objects/associative.rs` | New `AssocEdgeActionParam::r2013_only_curve_values`: walks the curve by type (11, 17, 19, 23, 42, 47) and returns the indexes of the trailing reals that only R2013+ stores. | Used by the writer below; the curve is an untyped value list. |
| `src/io/dwg/dwg_stream_writers/object_writer/associative.rs` | The `EdgeActionParam` writer leaves those values out before R2013. | A path array saved from 2018 to 2010 or older had two extra bits after each arc/ellipse: the reference application refused a 2010 file whose path was a single arc (`ErrorStatus=53`), and mis-read the rest of a composite path. |

## T499 changes (DXF status of an array-modify action body)

Comments carry `AWE (T499)`. See `docs/qa/array-assoc-t499.md` in the AWE CAD
repository. Written from black-box comparison of the DXF the reference CAD
application wrote itself for a drawing built by a public script
(`tools/acad-compare/t499/acad-replace.scr`) and from its reaction to DXF files
AWE wrote; no CAD vendor code or documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer/associative.rs` | `ACDBASSOCARRAYMODIFYACTIONBODY`: the status after the `AcDbAssocArrayModifyActionBody` subclass marker is written as group 90 instead of group 70. | The reference application writes `90 status, 90 count, 90 × 3 per location`. With group 70 it read the body but dropped the object that followed it in the file: the associative array whose action came next opened as a plain block reference (seen on a DXF with ten arrays, one of them with a replaced item). |
| `src/io/dxf/reader/section_reader/associative.rs` | The same record is read with the status in group 90; group 70 is still accepted when present (files written before this fix). | Reading the reference application's DXF took the status for the location count, so the replaced-item locations were lost. |

## T501 changes (block-record lookup of ACAD_TABLE entities before a DWG save)

Comments carry `AWE (T501)`. Performance; the one visible effect is that an
untouched `ACAD_TABLE` read from DWG is now replayed from its source record on a
same-version save instead of being re-encoded.
Found by timing the save of drawings with 1000 to 4000 tables
(`crates/awe-dwg/examples/table_bench.rs` in the AWE CAD repository).

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_writer.rs` | `prepare_database_references` no longer counts an empty `Table::block_name` as a mismatch with its block record when `block_record_handle` resolves to a complete record (a `*T` record without the anonymous flag is still repaired). | The DWG reader never fills `block_name`, so every table of a drawing read from DWG was "repaired" on every save: the document was copied, each block record cloned and replaced, and each table lost its verbatim source record and was re-encoded. 0.1 to 0.6 s per save at 2000 to 4000 tables, and tables were not replayed byte for byte on a same-version save. The table writer takes the block from the handle first, so the bytes of a re-encoded table do not change. |
| `src/io/dwg/dwg_writer.rs` | `prepare_database_references` resolves the block record of each `ACAD_TABLE` through a handle map built once (on the first table) instead of scanning the block table per table. The first record with a given handle still wins, and the lookup by block name is unchanged. | With one `*T` block per table the scan was quadratic: about 0.1 to 0.35 s of a save at 2000 tables on a drawing read from a file. |

