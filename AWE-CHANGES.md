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
Each fix carries an `AWE (T20/<id>)`, `AWE (T43/<id>)`, `AWE (T72/<id>)`, `AWE (T126/<id>)`, `AWE (T140/<id>)`, `AWE (T213/<id>)`, `AWE (T276)`, `AWE (T292)`, `AWE (T292b)`, `AWE (T319)`, `AWE (T483)`, `AWE (T499)`, `AWE (T511)`, `AWE (T545)`, `AWE (T552/<id>)` or `AWE (T566)` comment where its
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

## T511 changes (pre-R2010 table-wide override: header-row flag)

Comments carry `AWE (T511)`. See `docs/qa/table-roundtrip-t489.md` (section
T511) in the AWE CAD repository. Written from black-box observation of DWG 2004
and 2007 files the reference CAD application saved from drawings built by a
public script (`tools/acad-compare/t511/build-flags.lsp`: one table with only the
title row turned off, one with only the header row turned off, one with both,
tables with a table break), from the bit positions this reader reached on them,
and from the DXF the same application wrote for those drawings (group 93 flags,
groups 280/281); no CAD vendor code or documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_readers/object_reader/entities.rs` | `read_legacy_table_style_override`: flag `0x0002` (header row suppressed) reads no value bit; it sets `header_suppressed = Some(true)`. Flag `0x0001` still reads one bit (title suppressed). | With only `0x0002` set the record holds 14 bits after the cells (override bit, flags, three border-override bits); with `0x0001` 15 (one value bit); with `0x0003` also 15. The reader took a bit for `0x0002`, so the three border-override bits shifted and the record ran past its end (`Truncated DWG stream`). Every such ACAD_TABLE failed: a strict read of the file stopped (`Invalid record at handle …, type_code=-16`), a recover read dropped the table. The reference application writes `0x0003` on every table-break fragment after the first, so any table with a break saved to 2004/2007 hit this. |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | `write_legacy_table_style_override` writes no value bit for `0x0002`, and drops that flag unless `header_suppressed == Some(true)`. | Same layout on write (the old writer's extra bit made the record unreadable to strict readers). An override that shows the header row (DXF group 281 = 0) has no binary form; dropping the flag leaves the table following its style instead of hiding the row. |

## T529 changes (DXF group 1 of a multiline attribute)

Comments carry `AWE (T529)`. See `docs/qa/checklist/status.toml`
(`INSERT.from-file-save-audit`) in the AWE CAD repository. Written from the DXF
the reference CAD application saved for a drawing with multiline attributes
(`tests/fixtures/acad/blocks/blocks-ac1032.dxf`: group 1 of the multiline ATTDEF
and ATTRIB is empty, the value is in the embedded MTEXT); no CAD vendor code or
documentation was used.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` | `write_attribute_text_value` writes the attribute's own single-line value (ATTDEF `default_value`, ATTRIB `value`) as group 1, also for a multiline attribute; it no longer substitutes the embedded MTEXT value. The two callers pass only the value. | The writer put the MTEXT value in group 1, so a caller could not write the empty group 1 the reference application writes for multiline attributes (AWE empties the single-line value of re-encoded multiline attributes before a 2018+ save). The DXF reader still takes a non-empty embedded MTEXT value as the attribute value, so nothing is lost on read. |

## T545 changes (round-trip of 587 real drawings: AEC classes, R2000 styles, visual-style round-trip record, R2007+ strings in 2000/2004 proxies, empty linetype text)

Comments carry `AWE (T545)`. See `docs/qa/work-roundtrip-t545.md` in the AWE
CAD repository. Found by opening, saving (same version, 2018, 2004) and
reopening copies of 587 real drawings with AWE and comparing the records by
handle; the record layouts come from those files and from the public DWG/DXF
structure (proxy framing: T293). No CAD vendor code or documentation was used,
and no customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/classes/mod.rs` | New `DxfClassCollection::get_by_dxf_and_cpp_name`: the class with both names (case-insensitive), else the class `get_by_name` finds. | Architectural Desktop drawings list two classes under one DXF name with different C++ classes. The name index keeps only the last of them. |
| `src/io/dwg/dwg_stream_writers/object_writer/common.rs`, `native_architecture.rs`, `entities.rs`, `raw_proxy.rs`, `objects.rs` | AEC objects and entities are written with the number of the class that has their DXF **and** C++ name (`class_type_code_of`); the proxy written for an AEC object on another version names that class too (`write_raw_object_as_proxy` takes the C++ name); `proxy_class_id` keeps a proxy's class number while it still names a class of the proxy's DXF name, and only then falls back to the name lookup. | 25 of 587 real drawings: on a same-version save every AEC object of the first of two same-named classes was written with the second class's number, so it reopened as an object of the other C++ class (`AecDbDispRepBdgElevLinePlan` became `AecDbDispRepBdgSectionLinePlan`). Pre-R2013 targets that change version still rebuild the class table by DXF name and keep one of the two classes. |
| `src/io/dwg/dwg_writer.rs` | `prepare_legacy_document` keeps `ACAD_TABLESTYLE` (with a `TABLESTYLE` class) and `ACAD_MLEADERSTYLE` (with an `MLEADERSTYLE` class) on a save to the version the drawing was read from, also R2000. A down-conversion still removes them as before. | CAD hosts that know these styles write them into the R2000 files they save. The writer removed both dictionaries and their styles from every R2000 save: 9 of 587 real R2000 drawings lost all table and multileader styles on a plain same-version save. The style writers have one pre-R2010 layout, the one the reader read these records with. |
| `src/objects/stub_objects.rs` | `store_visual_style_roundtrip` leaves a visual style's `ACAD_XREC_ROUNDTRIP` record as it is when the record already holds every key/value pair it would write (the style was not edited), and the flags `RTVSPropertyOp58`–`62` (ids after the 58 properties) keep the value the record holds instead of 1. | 179 of 587 real R2004/R2007 drawings had their visual-style round-trip records rebuilt on every same-version save: groups reordered and those flags turned from 0 to 1. An edited style is still written from the model. |
| `src/io/dwg/raw_proxy.rs` | `custom_object_save`: a custom object whose R2007+ record has string-stream data is kept as a proxy on an R2000/R2004 target (the strings follow the class data, framed with their size and a set bit as `write_proxy_object_fields` writes since T293); it is still left out (`TextStream`) for R13/R14 targets. | 22 real AEC drawings lost about 300 AEC objects each, and 6 drawings their DATATABLE/DATALINK/TABLECONTENT objects, when saved as 2004. |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | `write_line_type`: a text element whose text is empty points at a NUL of the text area (the terminator of the last string written, or the zeroed area), not at offset 0. | Offset 0 is where the linetype's first text starts, so the empty element reopened with that text: 5 of 587 real R2010/R2013 drawings have a complex linetype whose second text element is empty, and every save gave it the first element's text. |
| `tests/awe_t275_regressions.rs` | `datatable_with_string_stream_is_kept_as_a_proxy_in_a_2004_save` replaces the test that expected the DATATABLE to be left out; an R14 target still leaves it out. | Behaviour changed above. |

## T552 changes (DWG 2004 visual styles with ACAD extended data)

Comments carry `AWE (T552/E1-VS)`. See `docs/qa/work-audit-t549.md` §4.1 in
the AWE CAD repository. Found by the reference CAD application refusing AWE's
2004 saves of 5 of 88 real drawings; the order of the extended data comes from
files that application saved as 2004 itself (and the fixture files of this
repository), not from any vendor code or documentation. No customer drawing is
in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_writers/object_writer/common.rs` | New `ensure_saved_by_object_version`, applied in the common object header for the VISUALSTYLE class on pre-R2010 targets (the R2010+ side still strips the marker, T43/M6): the ACAD values of the style (decoded record, else its verbatim block decoded in the source encoding) keep their order; a `AcDbSavedByObjectVersion` marker already there keeps its place and the 1070 version after it, a missing one is appended with version 0, and extra markers are removed. | `write_visual_style` passed the marker as an extra block that was merged as a modelled record: the merge replaced the first string of the ACAD values with the marker. A style with `AcRTDxfName`/`VISUALSTYLE` pairs (as the reference application writes them, with the marker last) became `AcDbSavedByObjectVersion`, `VISUALSTYLE`, …, and the version no longer followed the marker. The reference application could not read such a style and refused the whole file, on a same-version 2004 save as on a down-save to 2004. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | `write_visual_style` no longer builds the marker itself; it writes the common header with `write_common_non_entity_data`. | The marker comes from the change above. |

## T554 changes (Save As warns about data loss only when data is lost)

Comments carry `AWE (T554)`. See `docs/qa/work-roundtrip-t545.md` (section
T554) in the AWE CAD repository. Read-only addition; reader and writer are
unchanged.

| File | Change | Why |
|---|---|---|
| `src/document.rs` | New `CadDocument::version_locked_eed(target)`: the EED blocks of objects and table records (kept by handle) that a save to `target` leaves out, i.e. blocks that did not decode into a record when the save crosses the string encoding family (pre-R2007 code page vs R2007+ UTF-16), as `(handle, APPID name)`. | `has_version_locked_data` reports every drawing with object EED, although the writer re-encodes the decoded records across versions; AWE asked users to confirm data loss on 763 of 777 version-changing saves of real drawings where nothing was lost. The by-handle EED store is crate-private, so the host could not tell the blocks that really get lost. |

## T563 changes (DWG saves across versions: Visual LISP data objects, RapidRT render settings)

Comments carry `AWE (T563)`. See `docs/qa/work-audit-t549.md` (section T563) in
the AWE CAD repository. Found by the reference CAD application refusing AWE's
2004 saves of three real 2007 drawings and the 2018/2004 saves of a real 2013
drawing (AUDIT/RECOVER in that application, then bisecting the drawing until
one object class was left), and confirmed on drawings built by a public script
(`tools/acad-audit/t563/vlo-field.lsp`) and in memory. The record layouts come
from files that application saved itself; no CAD vendor code or documentation
was used, and no customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/raw_proxy.rs` | New `CustomObjectSave::Native`; `custom_object_save` takes `native` and returns it for an object of an unknown class (not AEC) whose record comes from an R2007+ file, is saved as 2004 and has no string-stream data. `custom_object_saves` allows it for `ObjectType::Unknown` only. | The reference application knows the `VLO-VL` class (Visual LISP data that `vlax-ldata-put` attaches to entities) and reads a proxy of it with that class's own reader. An R2007 body in a 2004 file failed (`eOutOfRange`, zombie object) and the FIELD (`AcObjProp`) and TABLECONTENT records read after it failed with `eWrongObjectType`: 3 of 88 real drawings needed RECOVER after a 2004 save. Its own 2004 save writes the object under its class, with the class data bits of the 2007 record minus the trailing string-stream flag. |
| `src/io/dwg/dwg_stream_writers/object_writer/raw_proxy.rs`, `objects.rs` | `write_raw_object_as_proxy` (and `raw_proxy_writable`) take `native`; for `Native` they write the common header with the class's type code, the class data bits as filed and the handle references, instead of a proxy. The payload and reference writers of `write_proxy_object_fields` are split out (`write_payload_bits`, `write_proxy_references`) and shared. AEC objects pass `native = false` and keep the T545 proxy. | Same as above. A 2004 record has no string stream, so only records without string data are written this way; others stay proxies. 2004 to R2007+ saves keep the proxy too (the reference application reads those). |
| `src/io/dwg/dwg_stream_writers/object_writer/class_object.rs` | `write_render_settings_data`: the RAPIDRTRENDERSETTINGS class version written is the record's value minus one when the drawing was read from an R2013 DWG, and the value itself otherwise, whatever the target. | The reader adds one to the stored value for R2013 files only; the writer took it back only when the target was R2013. An R2013 drawing saved as 2018 or 2004 stored 3 where the reference application stores 2 in all three versions: it could not read the object (`eDwgObjectImproperlyRead`), dropped the WIPEOUTs read after it (`eWrongObjectType`) and needed RECOVER. A drawing read from 2018 and saved as 2013 stored 1. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | `write_proxy_object_fields`: a proxy of the document read from a pre-R2007 DWG whose class data is in an R2007+ format (data format 27 or later), with no separate string bits, is split again on an R2007+ target (`split_inline_proxy_strings`): when its body ends with the inline framing (string bits, their size in one to three 16-bit words, a set bit), the string bits go to the string stream and the size and flag are dropped. | A real R2000 drawing that a newer release had saved holds its section and detail view styles as such proxies (the inline part decodes exactly into the styles' strings). Written unchanged into a 2018 file, the reference application looked for the strings in the string stream, made the four styles zombies and reported both style dictionaries (`eNotThatKindOfClass`). 2004 targets keep the inline form, which that application reads. |
| `src/io/dxf/writer/section_writer.rs` | `write_classes` writes each class (DXF and C++ name) once and leaves out class records named LWPOLYLINE, HATCH, XRECORD or LONG_TRANSACTION. Two classes sharing a DXF name with different C++ classes are both kept. | A real 2004 drawing has 643 class records for 299 names (those four built-in names 86 to 87 times each). The DWG writer keeps the table as read, since DWG classes are positional; the DXF writer copied all 643 records, where the reference application writes 294 for the same drawing. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | `is_writable_object`: MATERIAL objects are written from R2004 on (before: R2007+ or the source version), in the pre-R2007 layout `write_material` and the reader already share. | The `ACAD_MATERIAL` dictionary of a 2007+ drawing saved as 2004 was written empty while the material records stayed in the file unreferenced; the reference application dropped them with their extension dictionaries (`FBXASSET`, 19 of 88 real drawings) and made new default materials under new handles. Its own 2004 save keeps them. The R2007+ material fields (translucence, self-illumination, ...) are still not carried in a round-trip record, as that application does. |

## T565 changes (DWG read: block entity lists as the reference application sees them)

Comments carry `AWE (T565)`. See `docs/qa/work-audit-t549.md` (section T565)
in the AWE CAD repository. Found on real drawings of the T549 sample by
comparing the reference CAD application's entity counts with the block
record lists the reader decodes (observed behaviour only; no vendor code or
documentation). No customer drawing is in the tests. The reader changes need
no writer change for E3 (the writer already writes unlisted entities, T276);
w0048 also needs the last row.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_document_builder.rs` | **E3.** New `owned_list_before_dangling`: pass 1 keeps, from an R2004+ block record's owned-entity list, only the entries before the first non-null handle the object map does not hold. Those form the record's source list (`block_entity_handles`) and the binary owner map; the entities after the break, whose owner is that record, become unlisted records (kept, in no list). A handle the map holds but the reader could not decode does not end the list. | AC1018 drawing w0085: the `*Model_Space` list names 2 607 entities, then 5 handles that are in no object map, then 1 637 more entities. The reference application counts exactly 2 607 in model space; AWE drew all 4 244, and its save listed them all, so the application showed 1 637 extra entities. Of the 88 sample drawings only this one has such a list. |
| `src/io/dwg/dwg_document_builder.rs` | New `r2004_entity_list_is_complete`: an xref block record (R2004+, and R13-R2000 where it stores no chain) counts as a complete, empty list, so an entity whose owner handle names the xref record is unlisted instead of a member. | AC1032 drawing w0048: 7 TEXT have an xref record as owner and no list names them; the reference application does not count them. AWE made them members of the xref record, whose contents the writer never writes, so every save dropped them. As unlisted records they are no longer drawn as part of the xref. Keeping them on save also needs the writer change below. |
| `src/io/dwg/dwg_document_builder.rs` (tests) | `owned_list_ends_at_the_first_handle_missing_from_the_object_map`, `entities_after_a_dangling_list_entry_are_unlisted_and_kept`, `entity_owned_by_an_xref_record_is_unlisted_not_a_member`. | Unit tests for the above. |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | `write_block_entities` writes the unlisted entities of an xref block record (after its BLOCK marker, unlinked, outside the list), as for any other record. Members of an xref record (resolved xref geometry, upstream issue #268) are still never written. | w0048 above: with the reader change alone the 7 TEXT were still dropped on every save. Test: `crates/awe-dwg/tests/it/block_lists_t565.rs` `entity_owned_by_an_xref_record_is_unlisted_and_kept`. |

## T566 changes (faster DWG reading, less memory)

Comments carry `AWE (T566)`. See `docs/qa/work-perf-t546.md` (section T566)
in the AWE CAD repository. Same documents are read and saved; only the time
and memory to read them change. Found by profiling the reader on real
drawings (a 2013 drawing with 271 000 DGN line-style objects spent half of its
read cloning and rehashing 2 KB `ObjectType` values).

| File | Change | Why |
|---|---|---|
| `src/document.rs` | `original_objects` holds a new crate-private `OriginalObject` (boxed dynamic-block, associative or DGN line-style object) instead of a whole `ObjectType`; `OriginalObject::describes` compares it with the current object. | Only these kinds are compared on write. Every `ObjectType` is 2 KB inline (its largest variant), so the old map cost ~1 GB and a third of the read on that drawing. |
| `src/io/dwg/dwg_document_builder.rs` | (1) `original_objects` keeps only the kinds above, collected into a map sized once. (2) The object table is reserved once for every non-entity record before pass 2. (3) Object EED is decoded in parallel (`filter_map_slice`) into a map sized once; the owners are chosen exactly as before. | (1) see above. (2) Growing it batch by batch rehashed the 2 KB values several times (a quarter of the read). (3) 210 000 objects with EED were decoded one by one into a growing map. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | `write_object` compares through `OriginalObject::describes`. | Follows the type change; same rule (source record re-emitted only while the object equals its image and the extension dictionary is unchanged). |
| `src/entities/ole2frame.rs` | `encoded_payload` is split: new crate-private `envelope_bytes` (the DWG wrapper before the storage). | Lets the picture be found without encoding the storage. |
| `src/entities/ole_presentation.rs` | `Ole2Frame::presentation` reads the streams from the decoded compound file, in directory order (a storage, then its entries depth first, first stream of the name; an empty one counts as missing), as `extract_presentation` finds them in the encoded payload. It falls back to the encoded payload when the compound file would not be found there (a signature earlier in the wrapper or leading records, or past the first 4096 bytes) or no stream holds a picture. New `Ole2Frame::user_type`, the same for `ole_user_type`. | The host asks for the picture on every display rebuild; each call encoded the whole compound file and parsed it back (9.5 % of the main thread on drawings with OLE frames). |
| `src/io/dwg/dwg_writer.rs` | Test `original_objects_hold_only_the_compared_kinds`. | |
| `tests/awe_t566_regressions.rs`, `Cargo.toml` | New test target: object and entity EED of 600 objects survive two DWG saves (2004 and 2018) and the second save gives the same bytes. | `autotests = false`. |


## T572 changes (DWG saves: viewport SUN and R2007+ material settings on 2004, R2000 ACIS bodies on R2007+)

Comments carry `AWE (T572)`. See `docs/qa/work-audit-t549.md` (section T572)
in the AWE CAD repository. Found on real drawings of the T549 sample (the SUN
of a 2018 drawing lost on a 2004 save; an R2000 drawing whose 65 REGIONs the
reference CAD application could not restore after a 2018 save, "Modeling
Operation Error 75005") and reproduced on a drawing built by a public script
(`tools/acad-audit/t572/sun-material.lsp`). The record layouts and values come
from files that application saved itself (2018, 2004, 2000 saves of the same
drawing); no CAD or modeler vendor code or documentation was used, and no
customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_writer.rs` | New `store_pre_r2007_roundtrip` (2004 saves, on the copy the writer already makes): the viewport table's extension dictionary gets an `ACAD_XREC_ROUNDTRIP` XRecord with, for each VPORT, groups keyed `VTR_<lower left x>_<y>_<upper right x>_<y>_<setting>` (three decimals): `VISUALSTYLE` 340, `GRIDDISPLAY` 70, `GRIDMAJOR` 70, `DEFAULTLIGHTING` 280, `DEFAULTLIGHTINGTYPE` 70, `BRIGHTNESS` 141, `CONTRAST` 142 and, when the viewport has one, `SUNID` 360 (the record then owns the SUN). Each MATERIAL gets an `ACAD_XREC_ROUNDTRIP` XRecord holding a `MATERIAL` group: 148 translucence, 149 self-illumination, 149 reflectivity, 93 illumination model, 94 channel flags, 282 mode, then the map sources 72, 77, 171, 175, 179, 273 (diffuse, specular, reflection, opacity, bump, refraction). Earlier groups of these keys are replaced, other entries kept. Only for drawings read from an R2007+ DWG: one read from a pre-R2007 DWG keeps the records it was read with, and a drawing made in code or read from DXF is saved as before (no SUN; default settings). | The reference application's own 2004 save of a 2018 drawing writes exactly these records (same keys, order, group codes and value types) and restores the settings from them. AWE wrote the SUN with no owner (2004 VPORT records have no SUN field), so that application dropped it, and the R2007+ material fields were lost. |
| `src/io/dwg/dwg_writer.rs` | New `prepare_pre_r2007_roundtrip` (R2007+ saves of a drawing read from a pre-R2007 DWG): the `VTR_` groups whose corners match a VPORT are put back on it (visual style, grid, default lighting, brightness, contrast, `sun_handle`; the SUN's owner becomes the VPORT) and removed; the viewport table's dictionary is kept, empty, as that application keeps it. The `MATERIAL` group is put back on the material's fields and removed; a dictionary left empty is removed with the material's link to it. | Saved as 2018, that application's 2004 file has the SUN on its viewport again and the material settings in the MATERIAL record, with no round-trip groups left. AWE does not edit these viewport and material fields, so the record holds their values. |
| `src/io/dwg/dwg_stream_writers/object_writer/common.rs` | New `has_saved_by_object_version`; a SUN written to a 2004 file gets the ACAD `AcDbSavedByObjectVersion` marker (1070 0) unless its EED already has one, as VISUALSTYLE does since T552. | The reference application writes the same SUN body in 2004 with that marker and refused AWE's 2004 file without it (`ErrorStatus 53`; RECOVER: SUN `eWrongObjectType`), seen once the SUN was kept (above) on a drawing whose SUN had never been saved down. SUNs of real drawings that had gone down and up before already carried the marker. |
| `src/entities/acis/upgrade.rs` (new), `src/entities/acis/mod.rs` | `SatDocument::upgraded_from_v400`: a SAT 4.0 document (which the parser lays out as 7.0 records with `0.0` edge parameters, `normalize_v400_tokens`) with every edge's start and end parameters computed from its vertices on its curve (line: projection on the direction; ellipse: eccentric angle, the end after the start, a closed edge one turn; a reversed edge takes the negated curve parameters), and a 7.0 header. `None` for 7.0+ documents and for bodies with another curve kind (left as before). | The SAB written for such a body kept the 400 header over 7.0-layout records with zero edge parameters. The reference application could not restore it in R2007+ files ("ASM body missing", modeling error 75005): 159 error lines and the REGIONs gone from their blocks on a real R2000 drawing saved as 2018. Its own 7.0+ saves of the same bodies hold these parameters; the computed ones equal its values on all 6 438 edges of that drawing (within 1e-9). |
| `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` | `sab_from_sat` writes a SAT 4.0 body through `upgraded_from_v400`. | Every R2007+ SAT-to-SAB path (inline SAB for 2007/2010, AcDs for 2013+, surfaces, history) goes through it. R2004 keeps a foreign SAT body as SAT text (T277). After the change the R2000 drawing above opens cleanly as 2010, 2013 and 2018 (AUDIT 0, the REGIONs' areas as in the original). |
| `src/io/dxf/writer/section_writer.rs` | `queue_sab_data` (DXF R2013+ ACDSDATA) does the same. | Same body data. |
| `src/io/dwg/dwg_writer.rs` (test `test_roundtrip_solid3d_r2004`), `tests/awe_t275_regressions.rs` (`custom_object_from_2004_is_kept_as_a_proxy_in_2018`), `tests/issue134.rs` (`opaque_auxiliary_objects_cannot_silently_disappear_on_version_change`) | Expectations brought in line with earlier writer decisions: a foreign SAT body stays SAT text in R2004 (T277); a proxy saved back to its own data format (2004) is the class's record again, byte for byte the record the 2004 file held (T318); an opaque object no longer blocks a save to another version, it is reported and kept as a proxy (T275). | These tests failed before T572; the writer behaviour they contradicted was chosen on the reference application's output. |
| `src/io/dwg/dwg_stream_readers/object_reader/tables.rs` (tests only) | `make_reader` sets up the string and handle streams of an R2007+ reader (`setup_text_and_handle`). | `dimstyle_control_lists_every_style_for_dxf_71_340` read every R2018 handle as 0 because the test reader had no handle stream; the reader and writer code under test were right. |
## T577 changes (DWG thumbnail written like the reference application)

Comments carry `AWE (T577)`. AWE now renders a thumbnail when it saves a DWG
(`awe-session`) and stores it in `CadDocument::preview`.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/preview.rs` | `build_preview` writes the 80-byte reserved header (code 1, all zeros) before a PNG image too, not only before a BMP. Test `png_roundtrips` checks the two descriptors and the PNG start offset. | AC1027 and AC1032 drawings saved by the reference application (AWE fixtures `tests/fixtures/acad/*-ac1027.dwg`, `*-ac1032.dwg`) hold header + PNG (`count = 2`); acadrust wrote the PNG alone. Observed file layout only. |

## T575 changes (DWG read: E8 drawings, linetypes sharing a name, recover)

Comments carry `AWE (T575)`. See `docs/qa/work-audit-t549.md` (section T575)
in the AWE CAD repository. Found on real drawings by comparing the reader's
records with the reference CAD application's AUDIT and RECOVER behaviour
(observed behaviour only; no vendor code or documentation). No customer
drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_document_builder.rs` | A linetype record replaces the default record of its name (ByBlock, ByLayer, Continuous), but never another record of the same file: a second source record of that name is added beside the first (`add_allow_duplicate`, as VPORT and LAYER do). Name lookups still find the first. | AC1015 drawing w0079 holds two LTYPE records whose names repeat other linetypes; the reference application's AUDIT reports the duplicate name and keeps both. The reader let the later record replace the earlier one, so the drawing lost linetypes on open and on every save: 2 in w0079 and 1 in each of 12 other drawings (13 of the 111 real drawings scanned); entity and object counts unchanged. |
| `src/io/recover.rs` | `recreate_missing_block_records` looks for the lost record's BLOCK/ENDBLK markers among the stored records; `CadDocument::entities()` hides markers, so they were never found and the recreated record lost its real name and markers. | Test `recover_recreates_the_block_record_an_insert_names` failed on `origin/main`. |
| `src/io/dwg/dwg_document_builder.rs`, `src/io/dwg/dwg_stream_readers/object_reader/common.rs`, `src/document.rs` | New `OBJ_FONT_TABLE_RECORD` (0x37). Strict and recover reads keep a record of that type which fails as a table record as an unlisted raw record (`font-table-record-kept`, a warning), so a drawing whose only damage they are opens without recover. New `CadDocument::font_table_records` and `drop_font_table_records`; the AWE save (`awe-dwg`) drops them. The acadrust writer alone still writes them back verbatim on a same-version save. | The reference application names these records AcDbFontTableRecord (E8: 457 records in 22 drawings, each holding only a handle and an empty EED list). It needs RECOVER for those drawings, its RECOVER keeps every one, and its save leaves them all out (5 drawings: RECOVER + SAVEAS keeps none of 106; the saves open normally, AUDIT 0). AWE's recover dropped them and its strict read failed on them. |
| `src/io/dwg/dwg_document_builder.rs` | New `owned_list_without_dangling`: a recover read drops the dangling handles of an R2004+ owned-entity list and keeps the rest; a strict read still ends the list at its first dangling handle (T565). | E8 w0063 (AC1032): `*Model_Space` lists 533 handles, 18 of them in the object map, scattered through the list; after RECOVER the reference application counts exactly those 18. AWE kept 4 and left 1 294 entities of ordinary blocks out of their blocks the same way. Also gives w0444 the application's model space count (13 377). |
| `src/io/dwg/dwg_document_builder.rs`, `src/document.rs`, `src/document/semantic_inventory.rs` | A strict read that ends an owned-entity list at its first dangling handle while later entries name records the file holds records the block and the number left out (`CadDocument::truncated_block_lists`, new crate-private field) and adds an `owned-list-truncated` warning. Nothing else changes: those entities stay unlisted (kept, written back unchanged on a same-version save, not drawn). | The reference application opens T549 w0085 normally with 2 607 entities in model space and counts 4 244 after RECOVER; E8 w0063 likewise (4 vs 18). The host now suggests RECOVER. Of 116 real drawings scanned only these two report it (w0063: 652 blocks, 1 308 entities; w0085: model space, 1 637). |
| `src/io/dwg/dwg_stream_readers/object_reader/entities.rs` | `read_table_cell` reads the linked-data field as flags (bit 0: a data-link block follows) instead of comparing it with 1. | AC1024 drawing E8 w0010 stores 3 on cells of a table linked to a data link; every such table was misread from that cell on and recover dropped the ACAD_TABLE. The writer still writes the field as 0/1 (T572 scope). |
| `src/io/dwg/read_e8_t575.rs` (tests), `src/io/dwg/mod.rs`, unit tests in the files above | `two_linetype_records_of_one_name_are_both_kept` (AC1015-AC1032, open and second save); `font_table_records_are_kept_on_read_and_can_be_dropped` (strict and recover reads keep the 0x37 records byte for byte, the writer keeps them, `drop_font_table_records` leaves them out; 0x36 still fails a strict read); `a_recover_read_skips_the_dangling_handles_of_an_owned_list`; `a_cell_with_linked_data_flags_3_reads_its_data_link`. | |

Settled: the reference application's RECOVER of w0085 counts 4 244 in model
space, as an AWE recover read does; its normal open counts 2 607, as an AWE
strict read does.

## T581 changes (DWG saves: unlisted raw records across versions, linked table cells, DATALINK)

Comments carry `AWE (T581)`. See `docs/qa/work-audit-t549.md` (section T581)
in the AWE CAD repository. Found on real drawings (E8 w0010, AC1024: a table
linked to a data link; the unlisted raw records of the E8 drawings) by
reading their records and comparing with what the reference CAD application
writes; observed file layout only, no vendor code or documentation. No
customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/entities/table.rs`, `src/io/dwg/dwg_stream_readers/object_reader/entities.rs`, `src/io/dwg/dwg_stream_writers/object_writer/entities.rs`, `src/io/dxf/writer/section_writer.rs` | New `TableCell::linked_data_field` (the R2010+ linked-data field as read; serde default 0) and `TableCell::linked_data_flags` (those bits with bit 0 set from `has_linked_data`). The DWG cell writer and the DXF writer (group 92) write `linked_data_flags()`; the DWG reader keeps the whole field. The DXF reader is unchanged (a DXF-read cell writes 0/1 as before). | w0010 stores 3 on the cells of a table linked to a data link (T575 reads it as flags); the writer wrote the field as 0/1, so every save turned 3 into 1. |
| `src/io/dwg/dwg_stream_readers/object_reader/class_object.rs`, `src/io/dwg/dwg_stream_writers/object_writer/class_object.rs` | DATALINK custom data, every version: each item is a soft pointer (reference code 4) with no string; the hard owner follows the pointers; values (DXF 304) are read only from what is left of the string stream (R2007+) or main stream (earlier), and written only when an item has one. | The reference application's DATALINK in w0010 ends its main stream with the item count and its string stream with the update status; the three items are code-4 pointers (the table among them), then a null hard owner. The codec read a string per item, ran out of string stream and kept the object as raw bytes (T575), so a version change wrote it as a proxy. Its writer filed the items as hard-owner references, which made the DATALINK own the table. The reference application's own 2004 save of that drawing keeps the same handle-only layout (it writes no interleaved strings before R2007), and AWE's 2004 save in the old interleaved layout did not open there (ErrorStatus 53). |
| `src/io/dwg/raw_proxy.rs`, `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | New `unlisted_raw_record_portable` and `CadDocument::unlisted_raw_records_dropped(target)`. `write_unlisted_raw_records` writes an unlisted raw record (an undecodable symbol-table record its control does not list, an AcDbFontTableRecord) on a same-version save and also between R2013 (AC1027) and R2018 (AC1032); other version changes leave it out as before, and the new method lists those (handle, record class such as `AcDbLayerTableRecord`). Class-based type codes are never moved. | The writer dropped these records on every version change and nothing reported it (the AWE save plan said nothing). R2013 and R2018 share the record framing, the common object data (data-store bit) and the table-record fields (no R2018 branch in the readers or writers), so the source bytes are valid there; every other pair differs in framing or common data. |
| `src/io/dwg/dwg_stream_writers/object_writer/mod.rs` | `write_with_class_metadata` prints phase times (`[perf] dwg-write-objects phase=…`) when `PERF` is set, like the section writers. | Used to look at `dwg_write_scaling` (below). |
| `tests/dwg_assoc_edge_arc.rs`, `tests/issue133.rs`, `tests/issue143.rs`, `tests/roundtrip.rs` | Expectations brought in line with earlier writer decisions: before R2013 an arc or ellipse edge has no trailing real and reads back as 0 (T483); orphaned entities of an erased block are kept unlisted with their owner on a DWG save instead of dropped (T276); inactive paper-space records store the bare `*Paper_Space` in the BLOCK_HEADER while the BLOCK marker keeps the layout name, and the marker names are the unique ones (T274/R13); the roundtrip comparison ignores the SEQEND records and vertex handles the writer adds (`6cfd98cb`). | These tests failed on `origin/main`; the writer behaviour they contradicted was chosen on the reference application's files. |
| `src/io/dwg/write_t581.rs` (tests), `src/io/dwg/mod.rs` | `unlisted_raw_records_move_between_r2013_and_r2018_and_are_reported_elsewhere` (every source/target pair of AC1015-AC1032: kept byte for byte exactly between equal versions and R2013/R2018, otherwise left out and listed by class); `table_cell_linked_data_flags_and_data_link_survive_r2010_plus_saves` (flags 3, 1, 2 and 0 through two saves and a 2018 save, the DATALINK and the cells' pointer kept); `data_link_items_are_filed_as_soft_pointers_without_strings` (record layout as the reference application's, AC1018, AC1024, AC1032); `data_link_values_survive_every_version` (an item with a value, AC1018-AC1032); `linked_data_flags_keep_the_source_bits`. | |

Still failing on `origin/main` and not changed here: `dwg_write_scaling`
(Windows debug build: 4x the blocks takes 11-17x as long; the per-phase times
show every phase, even one that only filters two handles per block, slowing
4-5x per operation, with no nested loop found, so it looks like allocator or
cache behaviour of the debug build rather than a quadratic writer path), and
`issue134::named_auxiliary_failures_are_preserved_in_strict_and_failsafe_reads`
(read side, T584).

## T584 changes (DWG read: whole-corpus round-trip after round 10)

Comments carry `AWE (T584)`. See `docs/qa/work-audit-t549.md` (section T584)
in the AWE CAD repository. Found by reading real drawings and checking every
stream of the record ends where the fields end (observed file contents and the
public DXF reference only; no vendor code or documentation). No customer
drawing is in the tests.

| File | Change | Why |
|---|---|---|
| unit tests in `src/io/dwg/dwg_stream_readers/object_reader/class_object.rs` | `data_link_custom_data_entries_are_soft_pointers_without_text`, `data_link_entry_text_is_read_when_the_string_stream_holds_it`, `data_link_without_entries_reads_its_hard_owner` pin the DATALINK read of T581 (above) on an AC1024 record: soft-pointer entries without strings, values read from what is left of the string stream, the hard owner after the entries. | T584 found the same layout on AC1024 drawing w0010 independently: the DATALINK with three entries (the ACAD_TABLE and two other objects, all soft pointers) has no string after the update status, and its main, string and handle streams end exactly after count, three handles and the null hard owner. Reading a string per entry ran past the string stream and kept the object as raw bytes (`custom-object-preserved`). T584's own reader fix was dropped for T581's when the branches met. |
| `src/io/dwg/dwg_document_builder.rs` | The T575 linetype rule ("a source record replaces the default of its name, never another source record") tracks the names imported from the file instead of the handle of the record the name finds. | A new document gives its default Continuous, ByLayer and ByBlock records handles in that order. When the file gives one of those handles to another of the three, the default looked imported, the file's record was added beside it and two records shared one handle; a same-version save then named Continuous ByBlock for every layer using it. Whole-corpus round trip after round 10: 95 of 587 WORK drawings (T545 w0321: LTYPE 0x13 Continuous became ByBlock, 8 layers changed; 4 713 layers in 87 drawings). Test: `default_linetypes_at_each_others_handles_keep_their_names` in `read_t584.rs` (failed on the T575 reader: two records at handle 17). |
| `src/io/dwg/dwg_reader.rs` | The message of a failed strict read skips the T575 warnings too (`font-table-record-kept`, `owned-list-truncated`), as it skips the kept-record warnings of T276. | E8 w0444 (AC1018): a damaged OLE2FRAME fails the strict read, but the error read "Entity list of block record 0x2 ends at dangling handle…", a warning of the same read, so the host named the wrong damage. Test: `src/io/dwg/read_t584.rs` (a damaged OLE2FRAME with a truncated model space list, and a damaged record after a kept font table record; both failed on the old reader). |
| `tests/issue134.rs` | A kept auxiliary object is a warning, not a recovered error (`!stats.recovered()`). | Failed since T276 (`b070b0ff`), which made kept records warnings so such drawings open normally. |

`tests/dwg_assoc_edge_arc.rs`, `tests/roundtrip.rs`, `tests/issue133.rs` and
`tests/issue143.rs` also failed on `origin/main`; T581 brought them in line
(above) and T584 keeps those versions.

## T590 changes (DWG read: a plot style dictionary with a dangling default)

Comments carry `AWE (T590)`. See `docs/qa/work-audit-t549.md` (section T590)
and `docs/qa/work-e8-t571.md` (§8) in the AWE CAD repository. Found on a real
drawing by comparing the reader's objects with the reference CAD
application's RECOVER log (observed behaviour only; no vendor code or
documentation). No customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_document_builder.rs` | New `rebuild_plot_style_dictionary`, run at the end of every DWG read (strict and recover) of an R2000+ drawing: when the `ACAD_PLOTSTYLENAME` dictionary (AcDbDictionaryWithDefault) has a default (340) or items naming objects the file does not hold, it keeps the dictionary's handle and its live items, drops the dead ones and sets a valid default: the live `Normal` item, else a new `Normal` placeholder, at the dangling default handle when no record of the file uses it (layers naming that handle as their plot style resolve again), else at a fresh handle. The read reports `plot-style-dictionary-rebuilt` (a warning; the read stays strict). | E8 w0063 (AC1032): the dictionary has no item and its default names a handle absent from the object map. The reference application opens neither the drawing nor any AWE save of it (which kept the dictionary as read) without RECOVER; its RECOVER log names only this dictionary (`eUnknownHandle`), then "Creating new ACAD_PLOTSTYLENAME dictionary", and the result opens normally. |
| `tests/dwg_write_scaling.rs` | The 9x bound (4x the blocks) holds for release builds; debug builds use 20x. | Measured on Windows: release 4.1-4.8x (linear); debug 5.5-8.4x idle and 11-17x under load (T581), from unoptimised allocator and cache behaviour, not a quadratic path. A quadratic writer is 16x before the debug overhead. |
| `src/io/dwg/read_t590.rs` (tests), `src/io/dwg/mod.rs` | `a_plot_style_dictionary_with_a_dangling_default_is_rebuilt` (AC1015-AC1032: strict and recover reads rebuild it with the placeholder at the missing handle, layer plot styles resolve, same-version, 2004 and 2018 saves read back without the diagnostic); `a_dangling_default_falls_back_to_a_live_normal_item` (a live `Normal` item becomes the default, a dead item is dropped, a sound dictionary is left as read with no diagnostic). | |


## T591 changes (DXF save and read: whole-corpus round trip)

Comments carry `AWE (T591)`. See `docs/qa/work-audit-t549.md` (section T591)
in the AWE CAD repository. Found by saving 587 real drawings as DXF (ASCII
2018 and 2004, binary 2018), reading them back and comparing with the drawing
read from DWG, and by comparing the DWG and the DXF the reference CAD
application wrote of the same drawing (AWE-made fixtures under
`tests/fixtures/acad/`). Observed file contents and the public DXF reference
only; no vendor code or documentation. No customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` | New `unknown_object_proxy`: an object the DWG reader kept as record bytes (`ObjectType::Unknown` with `raw_dwg_data` and no DXF groups, and AEC objects, `ObjectType::Arch`, read from DWG) is written as an `ACAD_PROXY_OBJECT`: class data bits, string-stream bits (R2007+ targets) and handle references as filed, the DWG format and maintenance release they were filed in, the class number its class has in the CLASSES section (500 + position, by DXF and C++ name as in T545; new `dxf_class_numbers`, `dxf_class_number`; the T563 filter moved to `dxf_classes`). AEC objects take the reactors and extension dictionary of the model, as the DWG writer's proxy does. `build_valid_handles` adds it once every handle it references is written; reactors and the extension dictionary are filtered like other objects. Left out as before: records that do not split, classes the CLASSES section does not list, string data a pre-R2007 target cannot frame, and data filed in a newer format than the target. | The DXF writer dropped every such object, and the dictionary entries naming them: DATATABLE of 2004 drawings (fixtures `leaders-ac1018`, `table-flags-t511-ac1018`), VLO-VL (122 in each of four WORK drawings), AEC objects (about 300 in each of five WORK drawings), application objects. The DWG writer already keeps them as proxies on a save to another version (T275). The reference application refuses a proxy body newer than the file it reads (T563), hence the version rule. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs`, `src/io/dxf/reader.rs` | MLEADERSTYLE: group 3 is the description, written from `description` and read into it; the name is the ACAD_MLEADERSTYLE dictionary key (new `name_multileader_styles`, run before the text-style rewiring; 3 stays the fallback). 300 is read as the default MTEXT contents (it was read as the description). The reader now reads 171, 172, 90, 40, 41, 297, 46, 47, 49, 140, 293, 141, 294, 177, 295, 143, 271-273 and 298, and reads 91/93/94 as CMC longs. The writer writes 179 (R2010+), 271-273 (R2010+) and 298 (R2013+), and 178 before 175/176. A style without 272/273 (pre-R2010) reads both as 9, as the DWG reader does (T274/R6). | The reference application's DXF writes the record in that order (fixture `leaders-ac1032.dxf`, styles `Standard` and `Annotative`, both described `Standard`). The old reader named both styles `Standard`, read colours as ACI, and left the draw orders, block settings, attachment direction and top/bottom attachment at their defaults; the old writer lost the description and the vertical attachment of every style. |
| `src/io/dxf/reader/section_reader.rs`, `src/io/dxf/writer/section_writer.rs` | LAYER: the reader reads 390 (plot style) and 347 (material); the writer writes 347 for R2007+ targets when the material is written. | Both were ignored on read, so every layer read from DXF lost its plot style and material (fixtures: layer 0 of `leaders-ac1032.dxf` has 390 F, 347 EE; the DWG read has the same). |
| `src/io/dxf/reader/section_reader.rs`, `src/io/dxf/writer/section_writer.rs` | WIPEOUT: the reader keeps the proxy graphics (92/160, 310) and drops one closing point of a polygonal boundary when it repeats the first; the writer now adds the closing point to every polygonal ring of three points or more, also one that already ends on its first point. | The reference application's DXF repeats the first point as the last (91 = 5 for four points, fixture `objects-ac1032.dxf`), its DWG does not, and the writer adds the point back (T126). The reader kept it, so each DXF round trip added a point, and dropped the graphics (WORK: 29 360 wipeouts in DXF 2018). Some DWG records of WORK drawings already end the ring on its first point (1 186 wipeouts, 199 drawings); the old writer wrote those unchanged, so the reader would have dropped a real point. |
| `src/io/dxf/writer/section_writer.rs` | XDATA handles (1005) are dropped only when they name an object or entity of the document that this writer leaves out (new `omitted_handles`, built with the valid handles). Null handles and handles the source file already left unresolved are written as filed. | The writer dropped every 1005 not in the written set, which shifted the values after it: `AcDbBlockRepETag` (1070, 1071, 1005) of dynamic-block representations lost its handle on every DXF save (WORK: ELLIPSE, TEXT, ATTDEF, DIMENSION, LEADER and ARC in many drawings). |
| `src/io/dxf/reader/section_reader.rs` | DIMSTYLE: DIMMZF and DIMALTMZF start at 100 when read from an R2010+ DXF, and stay 0 before R2010. | They have no DXF group; the reference application's DXF of the fixtures carries none, its R2010+ DWG holds 100, and the DWG record has no such field before R2010 (the DWG reader gives 0 there). The reader left 0 for every version, so every style read from an R2010+ DXF changed its sub-unit factors. |

## T601 changes (DWG read and write: MLEADERSTYLE, associative bodies before R2013)

Comments carry `AWE (T601)`. See `docs/qa/work-audit-t549.md` (section T601)
in the AWE CAD repository. Found by having the reference CAD application open
and AUDIT AWE saves of 120 real drawings, by comparing the DWG and the DXF it
wrote of the same drawing (AWE-made fixtures `tests/fixtures/acad/leaders/`,
`tests/fixtures/acad/arrays/`), and by its RECOVER log. Observed file contents
and the public DXF reference only; no vendor code or documentation. No customer
drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_readers/object_reader/objects.rs`, `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | MLEADERSTYLE: the bit after the scale factor is `is_annotative` (DXF 296), the next one `property_changed` (DXF 295). Reader and writer swapped. | The reference application's DXF of the fixture has 296 = 1, 295 = 0 for its `Annotative` style; the DWG read gave the reverse. Reader and writer used the same (DXF) order, so DWG round trips hid it, but every style read from DWG reported the wrong annotative flag and a DWG → DXF save changed it. |
| `src/io/dwg/dwg_document_builder.rs` | After reading objects, an MLEADERSTYLE with no name takes the key of the dictionary entry that holds it (as GROUP does). | The DWG record has no name field (the DXF group 3 is the description); every style read from DWG had an empty name. The DXF reader already names styles this way (T591). |
| `src/io/dwg/assoc_downgrade.rs` | On an R13-R2010 save, every parameter-based action body (array, array-modify, surface, smart-center, and annotation before R2010) still at action-body version 2 is written at version 1, also one no planned action moves parameters to, among them a body whose action is not in the drawing. New `action_body`, `Plan::body_versions`. | A WORK drawing (2018) held two `ACDBASSOCARRAYACTIONBODY` whose action was not in the file (the reference application leaves them out of its DXF). Only bodies of downgraded actions went to version 1, so these stayed at 2; the reference application refused the 2004 save (`ErrorStatus=53`; RECOVER: `eDwgObjectImproperlyRead` on both). At version 1 it opens with the AUDIT of the original, and the bodies are kept. |

## T610 changes (DXF write: records the reference application refuses; hatch view data before R2007)

Comments carry `AWE (T610/Dn)`. See `docs/qa/work-audit-t549.md` (sections
T600 and T610) in the AWE CAD repository. Found by having the reference CAD
application read AWE's DXF saves of 30 real drawings (DXFIN discarded 12 of
them) and by comparing with the DXF it writes of the same drawings and of
proxy objects it writes itself. Observed file contents and the public DXF
reference only; no vendor code or documentation. No customer drawing is in
the tests (`crates/awe-dwg/tests/it/dxf_writer_t610.rs`).

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | D1: BLOCKLOOKUPPARAMETER writes the subclass `AcDbBlockLookUpParameter` and `303 304 94`; BLOCKLOOKUPGRIP `AcDbBlockLookUpGrip`. The reader folds the `LookUp` spelling onto the names it looks up (new `canonical_dynamic_subclass`). | DXFIN: "Class separator for class AcDbBlockLookUpParameter expected", drawing discarded (4 of 30 WORK drawings). The old reader would also lose 94/303/304 of the reference application's DXF. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader/table_content.rs` | D2: `304 ACVALUE_END` after a table cell or data-map value only for R2007+ targets (new `write_acvalue_end`). The reader ends an R2004 value (no leading 93) at the first group outside the value body. | DXF 2004: "Premature end of object" in TABLECONTENT, drawing discarded. |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | D3: LAYER_INDEX has no `90` before its `8 / 360 / 90` entries; the reader takes a leading 90 as the old header only before any entry. | "Layer Name (group code 8) expected". |
| `src/io/dxf/writer/section_writer.rs` | D4, D6, D7: new `dxf_left_out_objects`: RAPIDRTRENDERSETTINGS, DGN line-style objects (`LSDEFINITION`, `LS*COMPONENT`) and a SPATIAL_FILTER without boundary points are not written; their handles leave the valid set, so dictionary entries, reactors and 1005 naming them go too. | RAPIDRTRENDERSETTINGS in its native form: drawing discarded (the reference application without the class writes a proxy; this writer has no encoder for its class data). DGN line styles: discarded; its own DXF has none. A filter with `70 0` and no `10` crashes DXFIN (access violation). |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | D5: a SHAPE without a name writes `70 <shape number>` and no `2`; the reader reads 70 as the number. | `2 ""`: "Undefined shape", drawing discarded. |
| `src/io/dwg/dwg_writer.rs`, `src/io/dxf/writer/mod.rs`, `src/io/dwg/dwg_stream_readers/object_reader/tables.rs` | D8: `prepare_pre_r2000_upgrade_to` (T275's R13/R14 upgrade, for an explicit target) also runs for R2000+ DXF: plot style dictionary with its `Normal` placeholder as every layer's plot style, plot settings dictionary, paper-space layouts. An R13/R14 layer reads lineweight Default (-3) instead of 0. | R14 drawing as DXF 2018/2004: "Error in LAYER Table / Did not receive PlotStyleName". The reference application writes `390` to a `Normal` placeholder and `370 -3`. |
| `src/io/dxf/writer/section_writer.rs` | D10: VERTEX takes its POLYLINE's true color and color book name (`420`, `430`) besides `62` (new `write_vertex_color`); a 2D vertex read from DWG keeps its handle. | AUDIT "AcDb3dPolylineVertex: color != owner's" for every vertex of a true-color polyline (477 in one drawing). |
| `src/io/dxf/proxy_strings.rs` (new), `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | D11: an R2007+ proxy body writes its string stream as `311` right after `162`/`96` (R2007+ DXF), or, in R2000/R2004 DXF, inline after the main data with its 16-bit size and a flag bit as the R2007+ DWG record lays it out (one `0` bit when empty). Readers take all three layouts (old acadrust appended bytes included). Proxies kept from a DWG may now carry a body newer than the DXF. Proxy objects and entities read from the source are renumbered (`91`) by this DXF's CLASSES (new `proxy_class_numbers`). | The reference application erased every proxy written the old way (DXF 2018 of AEC drawings: AUDIT 469-481, 1 of 300 kept); in its own layout it keeps 300/300 with their classes, also from DXF 2004 with a 2018 body, and rebuilds VLO-VL. It looks a class up by 500 + position in the DXF's CLASSES. |
| `src/io/dxf/writer/section_writer.rs` | D12: BLOCK writes one `8` (its own layer, `0` when that layer is not in the table); the extra `8 0` is gone, and `67` is not repeated. | Two layer groups per BLOCK. |
| `src/io/dwg/dwg_writer.rs`, `src/io/dxf/writer/section_writer.rs` | New `pre_r2007_hatch_views` / `prepare_pre_r2007_hatch_views`: an R2004-or-earlier DWG or DXF save leaves out `ACDB_HATCHVIEWCONTEXTDATA_CLASS` objects with the dictionary entries and reactors naming them. | The reference application's own 2004 save leaves them out; kept, its RECOVER drops each (`eWrongObjectType`, WORK w0147 2018 → 2004). |
| `tests/issue145.rs` | The proxy entity's class number is checked against the class's number in the DXF read back. | D11 renumbering. |

D9 (T610b, DATALINK, "Premature end of object"): `src/io/dxf/writer/section_writer.rs`
writes the entries as `94 <n>` and one `330` each, then the hard owner `360`,
then an empty data map (`305 CUSTOMDATA`, `1 DATAMAP_BEGIN`, `90 0`,
`309 DATAMAP_END`). Observed on the reference application's DXFOUT (2018 and
2004) of DATALINK objects it built with `entmakex` in its console, with and
without entries. The old writer put the entries inside the data map and the
owner after it. An entry with text (none seen) keeps it as `304` after its
handle; the reader already reads that layout.

The R2007-R2013 DXF proxy
layout with `311` follows the R2018 sample; only DXF 2018 and 2004 were
observed.

## T610b changes (DXF write: what the reference application refused after T610)

Comments carry `AWE (T610b)`. Found by the reference application's console
reading AWE's DXF saves of the same 30 WORK drawings again (build `a6af792e`),
by hand-editing those saves to confirm each fix, and by comparing with the DXF
it writes itself (`DXFOUT` of objects it built in its console). Observed file
contents only. No customer drawing is in the tests.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` | D9 (above, T610 section). | |
| `src/io/dxf/writer/section_writer.rs`, `src/io/dxf/reader/section_reader.rs` | Dimension context data (`ACDB_*DIMOBJECTCONTEXTDATA_CLASS`): group 2 is the dimension block's name (`*D19`), not its handle; a context whose block is not written (absent, or an orphan `*D` block left out since T72) is left out with its dictionary entry (new `dimension_contexts_without_block`). The reader looks the name up in the block table, and still takes a handle (older acadrust output). | DXFIN: "Invalid dimension block name", drawing discarded (WORK w0010 once D9 was fixed; an empty name is refused too). The reference application's DXF of the fixture `dims-ac1032` names the block. |
| `src/io/dxf/writer/section_writer.rs` | Leader context data (`ACDB_LEADEROBJECTCONTEXTDATA_CLASS`) has no `AcDbLeaderObjectContextData` subclass marker; its groups follow `AcDbAnnotScaleObjectContextData`. The reader already read both. | DXFIN: "Missing DXF group code: 1", drawing discarded (w0010). The reference application's DXFOUT of an annotative LEADER has no such marker. With the three fixes by hand, w0010 opens (AUDIT only for the entries the hand edit left). |

## T610c (AC1021 save: page layout knobs for the w0533 investigation)

Comments carry `AWE (T610c)`. See `docs/qa/work-audit-t549.md` (section
T610c). WORK w0533 saved as 2007 crashes the reference application; T601
found it depends on where the object pages are cut. T610c checked the AWE
save against the reference application's own 2007 save of the drawing with
a throw-away reader (outside the repository): Reed-Solomon parity (the AWE
encoder reproduces every parity block of the reference file), page checksums
(the AWE algorithm reproduces every stored checksum, odd page sizes
included), object CRCs, object map, and the R2007 string-stream framing of
every object are all consistent. The reference file cuts `AcDb:AcDbObjects`
into pages of varying size (56 320 to 70 400 bytes, each declaring its own
size) and keeps `AcDb:Handles` in one page; AWE cuts every 0xF800 bytes.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/file_headers/file_header_ac21.rs` | `set_page_ends`: a section can be cut at given offsets; each such page declares its own size, as the reference application's pages do. Without it, sections are cut as before. | Needed to try the reference layout. |
| `src/io/dwg/dwg_writer.rs` | `Ac21Layout` (environment `AWE_AC21_OBJECTS_PAGES=fixed:<n>` or `objects:<n>`, `AWE_AC21_HANDLES_ONE_PAGE`, `AWE_AC21_NO_LZ77`; a per-thread override for tests) applied to every AC1021 save. Unset, nothing changes. | Lets one build save the variants T601 made with a throw-away test (page size, cut at object starts, handle map in one page, no LZ77) from `awecad-cli`, for the reference application to open. |
| `src/io/dwg/write_t610c.rs` (tests) | `fixed_and_object_page_ends`, `layouts_read_back_the_same_drawing` (4 000 lines, every layout reads back the same; pages follow the layout; the default cuts at object starts). | |
| `src/io/dwg/dwg_writer.rs` | **Default since T610c:** `AcDb:AcDbObjects` pages of an AC1021 save end where an object starts, at most 0xF800 bytes each (`AC21_OBJECTS_PAGE_SIZE`); each page declares its own size. `AWE_AC21_OBJECTS_PAGES=fixed:63488` gives the old layout. | The reference application opened w0533's 2007 save (build `e90908e2` with the knobs) with AUDIT 0 when cut at object starts with pages of 57 344, 61 440, 62 464, 63 488, 65 536 and 70 400 bytes; cut every 63 488 or 65 536 bytes it crashed on open (as before), every 57 344, 61 440, 62 464, 70 400 or 31 744 it opened. The handle map in one page, or pages without LZ77, still crashed. |

## T618 (open DWG/DXF items after T610: SORTENTS, VERTEX linetype, scattered list handles)

Comments carry `AWE (T618)`. See `docs/qa/work-audit-t549.md` (section T618).
Each item was located with the reference application (console, AUDIT) on
hand-edited copies of AWE's saves of WORK drawings and, for SORTENTS, on the
reference application's own 2018 save of the source. Observed file contents
only. No customer drawing is in the tests (`crates/awe-dwg/tests/it/dwg_open_items_t618.rs`
builds every case in memory).

| File | Change | Why |
|---|---|---|
| `src/objects/sort_entities_table.rs` | New `entries_for_save`: the entries in table order, an entry whose sort handle an earlier one uses left out. The table itself is unchanged. Unit test `entries_for_save_keep_the_first_entry_of_each_sort_handle`. | WORK w0085 (AC1018): the `*Model_Space` table gives three sort handles to two entities each. AUDIT of the source: `eDuplicateKey` (4 lines); AWE's 2018 save: 6. The reference application's own 2018 save drops those entries (AUDIT 4); an AWE DXF keeping only the first entry of each key: 4. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs`, `src/io/dxf/writer/section_writer.rs` | `SORTENTSTABLE` writes `entries_for_save`. | As above. |
| `src/io/dwg/dwg_writer.rs` | New `superseded_sort_tables`: a sort table whose owner dictionary names another sort table under `ACAD_SORTENTS`. `prepare_superseded_sort_tables` leaves them out of a DWG save, with reactors naming them. | WORK w0611 (AC1027, E8): `*Model_Space` has the named table and a second one owned by the same extension dictionary but not in it (first entry a null entity, the rest identity pairs); another block has an empty one. AWE's saves: AUDIT `AcDbSortentsTable … eDuplicateKey` (DWG 12 lines, DXF 9). The DXF with the unnamed tables removed: AUDIT 0 (removing only the null entry: still 9). The reference application's RECOVER of the source ends with AUDIT 0 too. |
| `src/io/dxf/writer/section_writer.rs` | `dxf_left_out_objects` also leaves out `superseded_sort_tables`. | As above. |
| `src/io/dxf/writer/section_writer.rs` | `write_vertex_color` (VERTEX of 2D/3D polylines, polyface and mesh vertices) also writes the owner's linetype (`6`) when it has one. | WORK w0085 → DXF 2018: AUDIT `AcDb2dVertex: linetype != owner's` ×1 152. The reference application's DXFOUT of the same drawing writes `6` on each VERTEX, as on its POLYLINE. |
| `src/io/dwg/dwg_document_builder.rs` | New `owned_list_dangling_runs` (runs of dangling handles followed by an entity). A strict read of a drawing in which some R2004+ owned-entity list has more than one such run reads every list with the recover rule (`owned_list_without_dangling`) and reports `owned-list-dangling-skipped` (warning) instead of `owned-list-truncated`. One run still ends the list (T565). Unit test `dangling_runs_count_the_breaks_followed_by_an_entity`. | E8 w0063: dangling handles scattered through 652 lists (`*Model_Space`: 533 handles, 18 in the map); the reference application opens it only through RECOVER, then counts 18 entities in model space. The strict read kept 4. w0085 (one run of 5) is opened normally by the reference application with the list cut (T565). Among 587 WORK drawings only these two have dangling list entries followed by entities. |
| `src/io/dwg/dwg_reader.rs` | `owned-list-dangling-skipped` joins the kept-record diagnostics a failed strict read does not name as its cause. | As `owned-list-truncated` (T584). |

## T623 (SORTENTS entries the reference application drops on save)

Comments carry `AWE (T623)`. See `docs/qa/work-audit-t549.md` (section T623).
Observed on WORK w0085 (AC1018) with the reference application's console:
its own `SAVEAS 2018` of the source, read back and compared entry by entry
with AWE's 2018 save. No customer drawing is in the tests
(`crates/awe-dwg/tests/it/sortents_save_t623.rs` builds the case in memory).

| File | Change | Why |
|---|---|---|
| `src/objects/sort_entities_table.rs` | New `entries_for_save_in(exists)`: `entries_for_save` without an entry whose entity is null or not in the drawing, or whose sort handle is its own entity handle. Unit test `entries_for_save_in_drop_missing_and_self_keyed_entities`. | w0085 `*Model_Space` table: 4 244 entries, 1 640 naming handles that are no entity, 2 keyed by their own entity. The reference application's 2018 save keeps the other 2 602, same order (AUDIT 4, as the source); AWE's 2018 DWG keeps all (AUDIT 6, two errors with no message line). A self-keyed entry is the default key: AWE's draw-order reader already ignores it. |
| `src/objects/sort_entities_table.rs`, `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` | New `entries_to_write(document, also)`: an entity counts only when the entity list of the table's block record holds it (owner handle when the record lists nothing). `SORTENTSTABLE` writes it. | As above. Build `348d2ea6` (existence only) and `728cfc4a` (owner handle) both left 3 874 entries, AUDIT 6: the 1 272 entities are owned by model space but its entity list does not hold them (unlisted, T581). Only the list matches the reference application's 2 602. |
| `src/io/dxf/writer/section_writer.rs` | Same in DXF (`write_sort_entities_table` takes the document), also requiring the entity among the handles the file holds. | DXF already reported 4 (the DXF reader of the reference application ignores those entries); written the same way so both formats carry the same table. |

## T708 (DXF header variables the writer left out)

Comments carry `AWE (T708)`. Names and group codes follow the public DXF
reference (HEADER section) and the reader already in this crate. Not yet
compared with the reference application's DXFOUT: the unit of `$CHAMFERD` and
the first version that carries `$DIMASSOC`.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` (`write_header`) | Writes `$LIMCHECK`, `$CHAMFERC`, `$CHAMFERD`, `$CMLJUST`, `$CMLSCALE`, `$USERI1`-`5`, `$USERR1`-`5`; `$DIMASSOC` (group 280) since AC1018. | The reader knew them, the writer did not: DWG → DXF lost them. |
| `src/io/dxf/writer/section_writer.rs` (`write_header`) | Writes `$DIMAZIN`, `$DIMALTRND`, `$DIMUPT`; `$DIMTXTDIRECTION` since AC1024. | The header holds the values in use, which can differ from the current dimension style; left out, they came back as defaults. |
| `tests/dxf_header_vars_t708.rs` | `variables_are_written_and_read_back`, `newer_variables_stay_out_of_older_files`. | |

## T714 (null references in an XRECORD)

Comments carry `AWE (T714)`. 1 drawing of AC1015, 25 of AC1018 and 53 of AC1032
(repository fixtures and T717 files) were read with a script: none of their
XRECORDs has a reference list, handles (330-369 and 390) are in the payload only. The list
comes from files this crate wrote.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_readers/object_reader/objects.rs` (`read_xrecord`) | A null reference is kept when the 330-369 value at the same index is null in the payload; any other null still ends the list. Tests there and in `tests/xrecord_null_references_t714.rs`. | A layer state names a removed layer with a null 330: the list was cut at that entry, and an untouched record was saved with the shorter list. |

## T719 (color book name of a gradient stop in DXF)

Comments carry `AWE (T719)`. Group 431 was measured on the reference
application (T717): `BOOK$COLOR` after the 421 of the stop. Only the name is
kept; the crate has no color book data.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/reader/section_reader.rs` (HATCH, 450 block) | 431 goes to `book_name` and `color_name` of the last stop. | It ended the gradient block, so the name was lost, and so were the later stops and the 470 gradient name. |
| `src/io/dxf/writer/section_writer.rs` (`write_hatch_gradient`) | Writes 431 after 421 when the stop has a name. | DWG → DXF lost it; the DWG side already kept it. |
| `tests/hatch_gradient_dxf_tags.rs` | `color_book_name_is_read_with_its_stop`, `dxf_keeps_gradient_color_book_names`. | |

## T734 (nodes of a 2D constraint group)

Comments carry `AWE (T734)`. Measured on the 45 groups of
`tests/fixtures/acad/dynblocks/cons-ac1032.dwg` and the reference application's
own DXF of it, and on the 9 definition groups of `cons-ac1018.dwg` (T735).

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_writers/object_writer/associative.rs`, `src/io/dxf/writer/section_writer/associative.rs` | The datum line index of a constraint node is written by class (`has_datum_line_index`): always for `AcHorizontalConstraint` and `AcVerticalConstraint` (0 when the model has none), never for `AcParallelConstraint`. | The writers followed the `Option`, the readers follow the class: one `None` shifted every later node and the whole group was lost on the next read. |
| `src/objects/associative.rs` (`effective_next_node_id`) | Raised to the largest node id instead of one past it. | Every measured group holds exactly the largest id (RECT: 34 with nodes 1-34, 27 deleted). A save to another version wrote 35. |
| `src/io/dwg/dwg_document_builder.rs` (true names of anonymous definitions) | Also reads `AcDbDynamicBlockTrueName2`. | A DWG 2004 definition with constraint parameters is stored as `*U1` with its name under that application, so the block opened without its name (`cons-ac1018.dwg`). |
| `tests/associative_constraint_group.rs` | `datum_line_index_follows_the_class_not_the_option`. | |

## T738 (copying a block with a 2D constraint network)

Comments carry `AWE (T738)`. Measured on the 36 `*U` blocks of
`tests/fixtures/acad/dynblocks/cons-ac1032.dwg` and the reference
application's own DXF of it (T735): each holds its own copy of the network of
its definition, and the dependencies of all copies on one parameter form one
list, in file order.

| File | Change | Why |
|---|---|---|
| `src/document/block_graph.rs` (`export_block_graph`, `import_block_graph`) | The graph also carries the objects of a constraint network (`Network`, `ConstraintGroup`, `Variable` and the three dependency kinds). Any other associative object, a missing piece, or a dependency on something that is not an entity of the block still gives `None`. | A block with constraints was pasted into another drawing without them. |
| `src/document/block_graph.rs` (`BlockGraph::required_members`) | The source entities the constraints need a copy of. | The caller must refuse the import when one has no copy, or a source handle would stay in the target. |
| `src/document/block_graph.rs` (`settle_dependencies`, `append_dependencies`) | Reactors and the dependency lists (`read_dependency` previous, `node` next) are rebuilt for the copy. | The source's reactors and list ends name source objects. |
| `src/document/block_graph.rs` (`copy_constraint_network`, `remove_constraint_network`) | New: the same copy within one drawing, and its reverse. | A `*U` block needs its own network. Without one the reference application changes the value and leaves the geometry (T743). |
| `tests/constraint_network_copy_t738.rs` | `a_copy_is_linked_in_and_removed_without_trace`, `a_graph_with_constraints_names_the_entities_it_needs`, `a_block_without_constraints_needs_nothing`. | |

## T737 (DXF of constraint parameters)

Comments carry `AWE (T737)`. Measured by T729 on the reference application's
own DXF of `cons-ac1032.dwg` and `cons-ac1018.dwg`: it discarded every DXF this
crate wrote of a block with constraint parameters ("Invalid or incomplete DXF
input"), and opened all 4 with an audit of 0 once these three points were
corrected by hand.

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` (`BLOCK*CONSTRAINTPARAMETER`) | Minimum, maximum, increment and list of the value set are 141, 142, 143, 144, not 128-131. `BLOCKANGULARCONSTRAINTPARAMETERENTITY` follows by analogy, not measured. | Same groups as the other parameters. |
| `src/io/dxf/writer/section_writer.rs` (`BLOCKANGULARCONSTRAINTPARAMETER`) | 305 and 306 come before the points 1011 and 1012. | Order of the reference application. |
| `src/io/dxf/writer/section_writer.rs` (`ACDB_DYNAMICBLOCKPROXYNODE`) | No `100 AcDbDynamicBlockProxyNode`. | The record ends after the evaluation expression. |
| `src/io/dxf/reader/section_reader.rs` (`dynamic_dxf_constraint_value_set`) | Reads 141-144, or 128-131 when there is no 141. The older order and the extra marker still read. | DXF files written before this fix must open with their values. |

Tests: `crates/awe-dwg/tests/it/dxf_constraint_param_t737.rs`.

## T739 (public names of dynamic definitions in a 2004 DXF)

Comments carry `AWE (T739)`. Measured on `cons-ac1018.dxf`, the reference
application's own DXF: its 9 definitions with constraint parameters are named
`*U1` to `*U9` in BLOCK_RECORD, BLOCK and INSERT, and carry the public name in
XDATA of the block record (`AcDbDynamicBlockTrueName2`), as in the DWG.

| File | Change | Why |
|---|---|---|
| `src/document/true_names.rs` (new) | Which applications hold the name, which blocks may lack it and which value it is. | One set of rules for both readers. |
| `src/io/dxf/reader.rs` | Before references by name are resolved, `restore_true_block_names` renames those blocks and re-points INSERT, DIMENSION, ACAD_TABLE, the BLOCK marker, the arrow names of DIMSTYLE and the header. A name that is already taken stays with its owner. | The DWG reader already did this; from DXF the blocks opened as `*U1`. |
| `src/io/dwg/dwg_document_builder.rs` | Uses the shared rules. | No change of behaviour. |

The DXF writer is unchanged: it writes such a definition under its public name,
as it does for a drawing read from DWG.

Tests: `document::true_names::tests`,
`crates/awe-dwg/tests/it/dxf_true_names_t739.rs`.

## T740 (text style of the rows of a TABLESTYLE)

Comments carry `AWE (T740)`. A DWG names the text style of a row by handle, a
DXF by name, and nothing turned one into the other. A drawing opened from DWG
and saved as DXF got `Standard` in all rows; one opened from DXF and saved as
DWG 2007 or older got a null handle. DWG to DWG kept the style.

| File | Change | Why |
|---|---|---|
| `src/objects/table_style.rs` (`resolve_row_text_styles`) | New, run by both readers from `restore_table_style_roundtrip`: the name follows the handle, and the handle is looked up when the file has the name only. | Either format can be written afterwards. |
| `src/io/dxf/writer/section_writer.rs` (`write_table_cell_style`) | Group 7 is the name of the text style the handle points at, and the stored name when there is no such style. | Same priority as the DWG writer; a stale name cannot get into the file. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs` (`write_legacy_table_row_style`) | The handle comes from `resolve_table_row_text_style`, like the R2010+ record. | A style built in memory with the name only was written with a null handle. |

Tests: `crates/awe-dwg/tests/it/table_style_text_t740.rs`.

## T740 (Standard text style of a new document)

Comments carry `AWE (T740)`. Both readers fill a new document, which has a
Standard text style. A drawing whose Standard was renamed got a second one on
open, and the next save wrote it. T743 measured that the reference application
renames Standard like any other text style. T326 is the same for DIMSTYLE in
DWG.

| File | Change | Why |
|---|---|---|
| `src/document/seeded_text_style.rs` (new, `drop_seeded_text_style`) | Removes the seeded style when the source has a usable text style and nothing falls back to Standard: no reference by that name, and no null or dangling handle, in text, attributes, shapes, multileaders, tables, their styles, dimension styles or complex linetypes. | One set of rules for both readers. Text whose style is missing draws and saves as before. |
| `src/io/dwg/dwg_document_builder.rs` (`drop_unsourced_standard_text_style`) | Calls it when no source STYLE is named Standard, all of them decoded, and TEXTSTYLE and DIMTXSTY are source styles. A seeded style that stays gets a new handle when a source style has its handle. | A renamed Standard keeps its handle, so both styles had the same one. |
| `src/io/dxf/reader.rs`, `src/io/dxf/reader/section_reader.rs` | The same, by the names in the header, before seeded entries are re-handled. When both styles have one handle and the seeded one stays, `rehandle_colliding_default_entries` re-points only the DIMSTYLEs that name it. | DIMSTYLE 340 of the file's style pointed at the seeded one afterwards. |
| `src/io/dxf/reader/section_reader.rs` (`read_dimstyle_table`) | When the seeded Standard and a style of the file have the handle in group 340, the name is that of the file's style. | The seeded one comes first in the table, so DIMTXSTY read as Standard and kept it. |

A DXF without a DIMSTYLE named Standard still gets the seeded DIMSTYLE, which
needs the Standard text style, so both stay.

Tests: `document::seeded_text_style::tests`,
`crates/awe-dwg/tests/it/standard_text_style_t740.rs`.

## T742 (TABLESTYLE names)

Group 3 of a TABLESTYLE is its description; the name is the key in the
ACAD_TABLESTYLE dictionary, as T591 and T601 found for MLEADERSTYLE. Measured by
T743: a style `KDUNG` made from `Standard` keeps the description `Standard`.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_stream_readers/object_reader/objects.rs`, `src/io/dxf/reader/section_reader.rs` | The text of the record goes to `description`. In DXF only the first group 3 counts. | It was taken as the name. |
| `src/document.rs` (`name_table_styles`), called by both readers | New: `name` is the dictionary key; without an entry, the description. | The record has no name. |
| `src/io/dwg/dwg_stream_writers/object_writer/objects.rs`, `src/io/dxf/writer/section_writer.rs` | Write `description`. | Writing the name lost the description. |
| `src/objects/table_style.rs` (`standard`) | Description `Standard`. | As in files of the reference application; the record of a new drawing does not change. |

Tests: `crates/awe-dwg/tests/it/table_style_names_t742.rs`,
`crates/awe-session/tests/it/table_import_t742.rs`.

## T742 (LWPOLYLINE vertex ids on saves before R2010)

Comments carry `AWE (T742)`. Extends T632, which only brought the ids of a 2004
file up to R2010+. Measured by T743: a 2018 drawing with a constrained polyline
in a dynamic block, saved by AWE as 2004, lost every attribute of the INSERT
when the reference application changed a value. The layout of the record comes
from `cons5-ac1018.dwg`, written by that application: 102 `VERTEXIDENTIFIER`,
310 = int32 values, vertex count plus one, then one id per vertex.

| File | Change | Why |
|---|---|---|
| `src/io/dwg/dwg_writer.rs` (`store_vertex_identifiers`) | New: a save as R2000 to R2007 writes the record from the vertex ids. An up-to-date record is left as read, other groups of the record stay. | These versions have no field for the ids on the vertex. |
| `src/io/dwg/dwg_writer.rs` (`restore_vertex_identifiers`), `src/io/dwg/dwg_reader.rs`, `src/io/dxf/reader.rs` | The ids go back on the vertices when a file is read, before `restore_constraint_vertex_ids`. | The list can follow an edit that changes the number of vertices. |
| `src/io/dwg/dwg_writer.rs` (`lift_vertex_identifiers`) | R2010+: ids already on the vertices win over the record; the group is dropped. Records are found from the XRECORD side. | The record may describe the polyline before an edit. No search of all objects for each polyline. |
| `src/document.rs` (`restore_constraint_vertex_ids`) | On a closed polyline the chain is turned so that the smallest id is on the first vertex. Only for files without the record. | Edges 7-5 and 5-6 of a triangle numbered 5, 6, 7 gave 7, 5, 6. |
| `src/io/dxf/writer/mod.rs` | The same step before a DXF is written. | DXF 2004 had neither the ids nor the record; DXF 2018 kept a leftover record. |

Measured in the reference application (T743): R2007 has the record like R2004,
R2010 has group 91 on the vertex, the list is split every 127 bytes, a vertex
added later has id 0, and the polylines of `*U` blocks have the record too.

Tests: `vertex_identifier_*`, `pre_r2010_saves_record_the_vertex_ids`,
`the_recorded_ids_follow_the_vertices_and_keep_other_groups` and
`a_long_vertex_id_list_is_split_and_read_back` in `dwg_writer.rs`;
`crates/awe-dwg/tests/it/vertex_ids_down_t742.rs`.

## T742 (cell overrides of an ACAD_TABLE in DXF)

Comments carry `AWE (T742)`. Measured by T743 in `tbl-2018.dxf`, written by the
reference application: the cells of the entity use the flat override bits, also
in a 2018 DXF. Group 91 is `0x40000` plus the bits (text height and colour
262184, alignment 262145, text style 262160).

| File | Change | Why |
|---|---|---|
| `src/io/dxf/writer/section_writer.rs` (`write_table_cell`) | Writes the cell through `TableCell::legacy_layout`, as the DWG writer does below R2010, with the row and column styles. | Bits of the R2010+ layout were taken for flat ones: an alignment override (0x10) was written as a text style. Overrides kept in the content (height, colour, text style) were lost. |
| same | Group 7 from the handle of the text style. | A table read from DWG has no name there. |
| same | Group 91/177 names the overrides that are written. | It was 0, or the value from before an edit. |
| same | A cell style without override bits writes nothing. | Every default value (text height 0.18) became an override of the cell. |
| `entities/table.rs` (`CellStyle::has_flat_word`) | A style built in memory with the flat bits, without `legacy_override_bits` and without any trace of the R2010+ layout, is written with those bits. | The change above took its word for R2010+ bits and dropped fill and borders. |
| `src/io/dxf/reader/section_reader.rs`, `section_reader/table_content.rs` | Groups 280, 281, 283 of the entity and 93 of a TABLECONTENT border are read as integers. | `as_bool` reads only groups 290 to 299: a suppressed title or header row came back, a hidden border was shown. |

Tests: `crates/awe-dwg/tests/it/table_dxf_overrides_t742.rs`,
`crates/awe-session/tests/it/table_copies_t742.rs`,
`tests/table_cell_conversion.rs`.

## T742 (borders of table cells below R2010)

Comments carry `AWE (T742)`. AutoCAD 2023 rejected a 2000, 2004 or 2007 drawing
with a cell that overrides the colour, weight or visibility of a border
(`ErrorStatus=53`, measured by T743); a 2010 save opened. Compared field by field
with a 2004 drawing AutoCAD saved from a 2018 table (cells (4,0) and (4,1), all
borders red and 0.50).

| File | Change | Why |
|---|---|---|
| `dwg_stream_writers/object_writer/entities.rs` (`write_table_cell_data`) | Sets a bit for the visibility of an edge (0x4000 top, 0x8000 right, 0x10000 bottom, 0x20000 left) and writes 0 for a visible edge. | The value was written without its bit, so the rest of the record was shifted. |
| same | Writes the edge flags (1 top, 2 right, 4 bottom, 8 left) from the overrides. | They were 0. |
| same | A cell without overrides has no style block. | The cells next to an edited one got a block with an empty word. |
| same (`write_table`), `entities/table.rs` (`share_right_borders`) | The right border goes to the left edge of the next cell. | AutoCAD keeps it there. |
| `dwg_stream_readers/object_reader/entities.rs` | Reads the visibility by its own bit. The form of earlier AWE builds (no such bit, no edge flags) is still read. | |
| `entities/table.rs` (`CellEdgeFlags`), both TABLECONTENT readers | The right edge is 32, inside horizontal is 2, as in the cell styles of a TABLESTYLE. | The right border of an AutoCAD cell was not found, and AWE wrote it as an inside one. |
| `dxf/writer/section_writer.rs` | Groups 91 and 172 get the same bits; borders in edge order. | |

| `io/dwg/flat_table_check.rs` (new), `dwg_writer.rs`, `error.rs` | Every table written in the flat layout (R2000 to R2007) is read back: the record must end where its data ends and give the same overrides. Otherwise the save fails with `DxfError::TableNotReadBack`. | One value without its bit makes AutoCAD reject the whole drawing. |
| `dwg_stream_readers/object_reader/entities.rs` (`read_table`), `dwg_document_builder.rs` | A flat record with the borders of an earlier AWE build loses its source bytes when it is read, so a save encodes it anew. Such a record is known by an edge with a colour, weight or visibility that the edge flags do not name (AutoCAD names each one) or, when the cell was copied from a flat cell of AutoCAD, by ending only when read the old way. | An unedited save to the same version kept the rejected record (measured by T743 on files of beta.29). |

| `dxf/writer/section_writer.rs`, `dxf/reader/section_reader.rs`, `entities/table.rs` | Groups 285, 286, 288, 289 of a cell: 1 is a hidden border, written only for an edge that overrides its visibility. A cell without edge flags (172) is from an earlier AWE build, where 1 was a visible border. | Measured by T743 on a DXF of AutoCAD 2023. |

| `dxf/writer/section_writer.rs` (`write_table_cell`), `dxf/reader/section_reader.rs` | A hidden border without a colour of its own is written with its colour bit and colour 0; the reader does not take that 0 for an override. | AutoCAD 2023 showed a border hidden with 1 in 285 to 289 but without a colour (measured by T743). Its own DXF always has weight -2, 1 and colour 0. |
| `dxf/writer/section_writer.rs` (`write_true_color`), `dxf/reader/section_reader.rs`, `section_reader/table_content.rs` | The true colours of a cell: in the entity 421 (fill), 422 (text), 423, 424, 426, 427 (right, bottom, left, top) after 63 to 69, in a TABLECONTENT 420 after 62. The overrides of the table itself have them too. | They were written and read as the nearest colour index. |
| `dxf/writer/section_writer.rs` (`write_table_cell_style`) | A true colour of a TABLESTYLE has its nearest index (it was 7), and 420, 421 come right after 62, 63. | As the other colours. |

| `entities/table.rs` (`with_row_borders`), `dxf/writer/section_writer.rs`, `dwg_stream_writers/object_writer/entities.rs`, `io/dwg/flat_table_check.rs` | The borders of the row styles of a 2010+ table go to its cells in a DXF and in a DWG before R2010. A border of the cell, or of the neighbour on that edge, wins. | A border set for the whole table was lost (measured by T743); the text colour and the fill were kept. |
| `entities/table.rs` (`data_row_overrides`), `dxf/writer/section_writer.rs` | The text, fill and border colours all data rows share are also written for the table (93, 94), with true colours, in the order of AutoCAD 2023: 63, 64, 283, then the borders 64, 65, 66, 63, 68, 69. Title and header rows are only in the cells (not measured). | As AutoCAD writes them (measured by T743). |

| `dxf/reader/section_reader.rs`, `entities/table.rs` (`join_flat_edges`) | The left edge of a cell is also read as the right border of the cell before it, the top edge as the bottom border of the cell above. Not along a merge over several cells (not measured). | AutoCAD 2023 writes the right and bottom borders of a cell only there; a 2018 DWG saved from such a DXF lost them (measured by T743). |

| `dwg_stream_readers/object_reader/objects.rs` (`read_table_style`) | A TABLESTYLE of 2010 or later whose record has no margins keeps the default 0.06. | They were read as 0; AutoCAD 2023 writes 0.06 for the same style in a DXF and uses it for the row heights (measured by T743). |

A flat DWG cell still gets the visibility of every edge with a line weight;
AutoCAD opens it and shows the same borders.

Tests: `tests/table_cell_conversion.rs`, unit tests in
`dwg_stream_writers/object_writer/entities.rs`.

## T738 (styles and round-trip records on R2000 saves)

Comments carry `AWE (T738)`. Compared bit by bit with two drawings AutoCAD 2023
saved as 2000 (`tests/fixtures/acad/t572/sun-material-ac1015.dwg` and one measured
by T743): TABLESTYLE, MLEADERSTYLE, MATERIAL and VISUALSTYLE are ordinary objects
of their class, in the layout this writer already used for 2004.

| File | Change | Why |
|---|---|---|
| `dwg_writer.rs` (`prepare_legacy_document`) | `ACAD_TABLESTYLE` and `ACAD_MLEADERSTYLE` are dropped below R2000 only. | Tables moved to another style; a MULTILEADER pointed at no object, which AUDIT cannot repair. |
| `object_writer/objects.rs` (`is_writable_object`) | Materials and visual styles are writable from R2000. | Their dictionaries were written empty. |
| `dwg_writer.rs` (`store_pre_r2007_roundtrip`), `object_writer/common.rs`, `objects/stub_objects.rs` | The viewport, SUN, material and visual style records of a 2004 save are written on a 2000 save. | The reference application writes the same ones. |
| `dwg_writer.rs` (`prepare_layout_shade_plot`, `restore_layout_shade_plot`), `dwg_reader.rs` | The shaded-plot settings of a layout go to and come from its `ACAD_XREC_ROUNDTRIP` record in a 2000 file. | The R2000 LAYOUT record has no field for them. |

Tests: `tests/dwg_legacy_styles.rs`,
`crates/awe-dwg/tests/it/down_2000_styles_t738.rs`, `sun_material_2004_t572.rs`.

## T738 (DATATABLE column type 6; objects kept raw in DXF)

Comments carry `AWE (T738)`. A 2004 DXF that AutoCAD 2023 wrote for a drawing
with a table was refused as a whole (`DATATABLE cell type 6`). The layout comes
from such DXF files and a 2000 DWG of the same drawing, measured by T743.

| File | Change | Why |
|---|---|---|
| `objects/class_object.rs`, both DATATABLE readers and writers | Column type 6 (hard owner): group 360 in DXF, a hard-owner handle in DWG. Types 7 to 11 have no sample and stay raw. | |
| `dxf/reader/section_reader.rs` (`read_objects`, `preserve_raw_object`), `dxf/reader/stream_reader.rs` (`log_record`, `rewind_record`) | An object whose reader returns `NotImplemented` or `InvalidFormat` is read again as `ObjectType::Unknown` with its raw groups, in strict and failsafe reads. | One object refused the drawing: an unknown DATATABLE column type, an unknown constraint node class, the extension data of a polar stretch action. |
| `dxf/reader.rs` | Such an object gives a warning and a `custom-object-preserved` diagnostic, as in DWG. | |
| `dxf/reader/section_reader.rs` (DATATABLE) | A table whose cells do not match its counts is kept raw. | Missing cells were made up, extra ones dropped. |
| same (`read_unknown_object_full`) | The handle and the owner are taken before the first group 100 and outside the 102 groups. | A reactor was taken for the owner and left its group on save. |
| `dwg/dwg_reader.rs` | A damaged AcDb:Template section is reported; a strict read goes on. | It holds only MEASUREMENT. |

`DwgWriter` still refuses a document with objects known only by DXF groups;
`awe-dwg` asks and leaves them out.

Tests: `tests/datatable_roundtrip.rs`, `tests/dynamic_action_codecs.rs`,
`crates/awe-dwg/tests/it/datatable_raw_t738.rs`.
