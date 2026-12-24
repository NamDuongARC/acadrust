//! AWE (T708): the DXF header variables the writer used to leave out are written
//! and read back: `$CHAMFERC`, `$CHAMFERD`, `$CMLJUST`, `$CMLSCALE`, `$LIMCHECK`,
//! `$USERI1`-`5`, `$USERR1`-`5`, `$DIMASSOC` and four `$DIM*`.

use std::io::Cursor;

use acadrust::types::DxfVersion;
use acadrust::{CadDocument, DxfReader, DxfWriter};

fn header_value(dxf: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = dxf.lines().map(str::trim).collect();
    lines
        .windows(4)
        .find(|w| w[0] == "9" && w[1] == name)
        .map(|w| w[3].to_string())
}

fn drawing(version: DxfVersion) -> CadDocument {
    let mut doc = CadDocument::with_version(version);
    let h = &mut doc.header;
    h.limit_check = true;
    h.chamfer_length = 12.5;
    h.chamfer_angle = 0.5;
    h.multiline_justification = 2;
    h.multiline_scale = 220.0;
    h.dimension_associativity = 1;
    (h.user_int1, h.user_int2, h.user_int3) = (11, -22, 33);
    (h.user_int4, h.user_int5) = (-44, 55);
    (h.user_real1, h.user_real2, h.user_real3) = (1.25, -2.5, 3.75);
    (h.user_real4, h.user_real5) = (4.5, 5.5);
    h.dim_alt_zero_suppression = 2;
    h.dim_alt_rounding = 0.25;
    h.dim_user_positioned_text = true;
    h.dim_text_direction = true;
    doc
}

fn write(doc: &CadDocument) -> String {
    String::from_utf8(DxfWriter::new(doc).write_to_vec().unwrap()).unwrap()
}

#[test]
fn variables_are_written_and_read_back() {
    let dxf = write(&drawing(DxfVersion::AC1032));
    for (name, value) in [
        ("$LIMCHECK", "1"),
        ("$CMLJUST", "2"),
        ("$DIMASSOC", "1"),
        ("$USERI1", "11"),
        ("$USERI5", "55"),
        ("$DIMAZIN", "2"),
        ("$DIMUPT", "1"),
        ("$DIMTXTDIRECTION", "1"),
    ] {
        assert_eq!(header_value(&dxf, name).as_deref(), Some(value), "{name}");
    }

    let back = DxfReader::from_reader(Cursor::new(dxf.into_bytes()))
        .unwrap()
        .read()
        .unwrap();
    let h = &back.header;
    assert!(h.limit_check);
    assert_eq!((h.chamfer_length, h.chamfer_angle), (12.5, 0.5));
    assert_eq!((h.multiline_justification, h.multiline_scale), (2, 220.0));
    assert_eq!(h.dimension_associativity, 1);
    assert_eq!((h.user_int1, h.user_int2, h.user_int3), (11, -22, 33));
    assert_eq!((h.user_int4, h.user_int5), (-44, 55));
    assert_eq!(
        (h.user_real1, h.user_real2, h.user_real3),
        (1.25, -2.5, 3.75)
    );
    assert_eq!((h.user_real4, h.user_real5), (4.5, 5.5));
    assert_eq!(h.dim_alt_zero_suppression, 2);
    assert_eq!(h.dim_alt_rounding, 0.25);
    assert!(h.dim_user_positioned_text);
    assert!(h.dim_text_direction);
}

#[test]
fn newer_variables_stay_out_of_older_files() {
    let r2000 = write(&drawing(DxfVersion::AC1015));
    assert_eq!(header_value(&r2000, "$DIMASSOC"), None);
    assert_eq!(header_value(&r2000, "$DIMTXTDIRECTION"), None);
    assert_eq!(header_value(&r2000, "$USERI5").as_deref(), Some("55"));
    let r2004 = write(&drawing(DxfVersion::AC1018));
    assert_eq!(header_value(&r2004, "$DIMASSOC").as_deref(), Some("1"));
    assert_eq!(header_value(&r2004, "$DIMTXTDIRECTION"), None);
}
