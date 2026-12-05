//! Runtime-generated school layout tests, entirely synthetic and in memory.
use std::fmt::Write as _;

const HEADER: [&str; 3] = ["Subject", "Grade", "Teacher"];
const BODY: [[[&str; 3]; 2]; 3] = [
    [
        ["French", "16.25", "E. Example"],
        ["Math", "15.50", "Eva Example"],
    ],
    [
        ["History", "13.75", "Example Eva"],
        ["Science", "17.00", "Ms Example"],
    ],
    [
        ["Arts", "14.25", "Eva Example"],
        ["Sport", "18.50", "EVA EXAMPLE"],
    ],
];
pub const CELLS: [[[&str; 3]; 3]; 3] = [
    [HEADER, BODY[0][0], BODY[0][1]],
    [HEADER, BODY[1][0], BODY[1][1]],
    [HEADER, BODY[2][0], BODY[2][1]],
];

fn stream(data: &[u8], attrs: &str) -> Vec<u8> {
    let mut result = format!("<< /Length {} {attrs} >>\nstream\n", data.len()).into_bytes();
    result.extend_from_slice(data);
    result.extend_from_slice(b"\nendstream");
    result
}

fn text(page: &mut String, x: i32, y: i32, content: &str) {
    let _ = write!(page, "BT /F1 14 Tf 1 0 0 1 {x} {y} Tm <");
    for b in content.bytes() {
        let _ = write!(page, "{b:02X}");
    }
    page.push_str("> Tj ET\n");
}

pub fn bulletin(decorated: bool) -> Vec<u8> {
    use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};

    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /Synthetic def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n95 beginbfchar\n",
    );
    for i in 32u8..=126 {
        let _ = writeln!(cmap, "<{i:02X}> <{i:04X}>");
    }
    cmap.push_str("endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [5 0 R 7 0 R 9 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /ToUnicode 4 0 R >>".to_vec(),
        stream(cmap.as_bytes(), ""),
    ];
    for (index, grid) in CELLS.iter().enumerate() {
        let mut page = if decorated {
            String::from("q 42 0 0 42 510 704 cm /Scan Do Q\n")
        } else {
            String::new()
        };
        text(&mut page, 48, 742, "SYNTHETIC SCHOOL REPORT");
        for (row, values) in grid.iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                text(
                    &mut page,
                    [48, 248, 360][column],
                    [355, 310, 265][row],
                    value,
                );
            }
        }
        let xobject = if decorated {
            "/XObject << /Scan 11 0 R >>"
        } else {
            ""
        };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 3 0 R >> {xobject} >> /Contents {} 0 R >>", 6 + 2 * index).into_bytes());
        objects.push(stream(page.as_bytes(), ""));
    }
    if decorated {
        let mut jpeg = Vec::new();
        let pixels: Vec<u8> = (0i32..48 * 48)
            .map(|p| {
                if (p % 48 - 24).abs() + (p / 48 - 24).abs() < 15 {
                    100
                } else {
                    255
                }
            })
            .collect();
        JpegEncoder::new_with_quality(&mut jpeg, 91)
            .encode(&pixels, 48, 48, ExtendedColorType::L8)
            .expect("encode synthetic linear grayscale image");
        objects.push(stream(&jpeg, "/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode /Width 48 /Height 48"));
    }
    let mut pdf = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = String::new();
    for (i, object) in objects.iter().enumerate() {
        let _ = writeln!(offsets, "{:010} 00000 n ", pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    pdf
}
