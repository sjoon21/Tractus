//! 순수 Rust 경량 OOXML(`.docx`) 생성기 (`src/tractus/export.py` 레이아웃 1:1 이식).
//! XML 1.0 허용 문자 검증 · `Apple SD Gothic Neo` 동아시아 글꼴 · `python-docx` 호환 스타일을 포함한다.

use std::fmt;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub const EAST_ASIA_FONT: &str = "Apple SD Gothic Neo";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocxError {
    InvalidXmlChar(char),
    Zip(String),
}

impl fmt::Display for DocxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidXmlChar(ch) => {
                write!(
                    f,
                    "All strings must be XML compatible: NULL or control character 0x{:02x}",
                    *ch as u32
                )
            }
            Self::Zip(msg) => write!(f, "zip error: {msg}"),
        }
    }
}

impl std::error::Error for DocxError {}

impl From<zip::result::ZipError> for DocxError {
    fn from(err: zip::result::ZipError) -> Self {
        Self::Zip(err.to_string())
    }
}

impl From<std::io::Error> for DocxError {
    fn from(err: std::io::Error) -> Self {
        Self::Zip(err.to_string())
    }
}

/// XML 1.0이 금지하는 제어 문자·특수 코드포인트를 걸러낸다 (`lxml` / `python-docx` 호환).
pub fn validate_xml_text(s: &str) -> Result<(), DocxError> {
    for c in s.chars() {
        let bad = (c < '\u{20}' && !matches!(c, '\t' | '\n' | '\r'))
            || matches!(c, '\u{FFFE}' | '\u{FFFF}');
        if bad {
            return Err(DocxError::InvalidXmlChar(c));
        }
    }
    Ok(())
}

fn push_xml_escaped(out: &mut String, s: &str) -> Result<(), DocxError> {
    validate_xml_text(s)?;
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub color: Option<&'static str>,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bold: false,
            color: None,
        }
    }

    pub fn bold(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bold: true,
            color: None,
        }
    }

    pub fn colored(text: impl Into<String>, hex: &'static str) -> Self {
        Self {
            text: text.into(),
            bold: false,
            color: Some(hex),
        }
    }
}

struct Paragraph {
    style: Option<&'static str>,
    runs: Vec<Run>,
}

pub struct DocxBuilder {
    paragraphs: Vec<Paragraph>,
}

impl Default for DocxBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DocxBuilder {
    pub fn new() -> Self {
        Self {
            paragraphs: Vec::new(),
        }
    }

    pub fn add_heading(&mut self, text: &str, level: u8) {
        let style = if level == 0 {
            Some("Title")
        } else {
            Some("Heading1")
        };
        self.add_paragraph(text, style);
    }

    pub fn add_paragraph(&mut self, text: &str, style: Option<&'static str>) {
        self.paragraphs.push(Paragraph {
            style,
            runs: vec![Run::plain(text)],
        });
    }

    pub fn add_rich_paragraph(&mut self, style: Option<&'static str>, runs: Vec<Run>) {
        self.paragraphs.push(Paragraph { style, runs });
    }

    fn render_document_xml(&self) -> Result<String, DocxError> {
        let mut xml = String::with_capacity(4096);
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push_str(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        );
        xml.push_str("<w:body>");
        for p in &self.paragraphs {
            xml.push_str("<w:p>");
            if let Some(st) = p.style {
                xml.push_str(r#"<w:pPr><w:pStyle w:val=""#);
                xml.push_str(st);
                xml.push_str(r#""/></w:pPr>"#);
            }
            for r in &p.runs {
                xml.push_str("<w:r>");
                if r.bold || r.color.is_some() {
                    xml.push_str("<w:rPr>");
                    if r.bold {
                        xml.push_str("<w:b/>");
                    }
                    if let Some(hex) = r.color {
                        xml.push_str(r#"<w:color w:val=""#);
                        xml.push_str(hex);
                        xml.push_str(r#""/>"#);
                    }
                    xml.push_str("</w:rPr>");
                }
                let needs_preserve = r
                    .text
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace)
                    || r.text
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace);
                if needs_preserve {
                    xml.push_str(r#"<w:t xml:space="preserve">"#);
                } else {
                    xml.push_str("<w:t>");
                }
                push_xml_escaped(&mut xml, &r.text)?;
                xml.push_str("</w:t></w:r>");
            }
            xml.push_str("</w:p>");
        }
        xml.push_str(
            r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#,
        );
        xml.push_str("</w:body></w:document>");
        Ok(xml)
    }

    pub fn finish(self) -> Result<Vec<u8>, DocxError> {
        let doc_xml = self.render_document_xml()?;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

            let entries: &[(&str, &str)] = &[
                ("[Content_Types].xml", CONTENT_TYPES_XML),
                ("_rels/.rels", PACKAGE_RELS_XML),
                ("word/_rels/document.xml.rels", DOCUMENT_RELS_XML),
                ("word/styles.xml", STYLES_XML),
                ("word/numbering.xml", NUMBERING_XML),
                ("word/document.xml", doc_xml.as_str()),
            ];
            for (name, body) in entries {
                zip.start_file(*name, opts)?;
                zip.write_all(body.as_bytes())?;
            }
            zip.finish()?;
        }
        Ok(cursor.into_inner())
    }
}

const CONTENT_TYPES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
</Types>"#;

const PACKAGE_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

const DOCUMENT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
</Relationships>"#;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults>
    <w:rPrDefault>
      <w:rPr>
        <w:rFonts w:eastAsia="Apple SD Gothic Neo"/>
        <w:sz w:val="21"/>
        <w:szCs w:val="21"/>
      </w:rPr>
    </w:rPrDefault>
  </w:docDefaults>
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:spacing w:after="160" w:line="259" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:eastAsia="Apple SD Gothic Neo"/>
      <w:sz w:val="21"/>
      <w:szCs w:val="21"/>
    </w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Title">
    <w:name w:val="Title"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:spacing w:after="300" w:line="240" w:lineRule="auto"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:eastAsia="Apple SD Gothic Neo"/>
      <w:sz w:val="56"/>
      <w:szCs w:val="56"/>
    </w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading1">
    <w:name w:val="heading 1"/>
    <w:basedOn w:val="Normal"/>
    <w:next w:val="Normal"/>
    <w:qFormat/>
    <w:pPr>
      <w:keepNext/>
      <w:spacing w:before="480" w:after="80"/>
      <w:outlineLvl w:val="0"/>
    </w:pPr>
    <w:rPr>
      <w:rFonts w:eastAsia="Apple SD Gothic Neo"/>
      <w:b/>
      <w:color w:val="2F5496"/>
      <w:sz w:val="32"/>
      <w:szCs w:val="32"/>
    </w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="ListBullet">
    <w:name w:val="List Bullet"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>
    </w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="ListBullet2">
    <w:name w:val="List Bullet 2"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr>
    </w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="ListBullet3">
    <w:name w:val="List Bullet 3"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:numPr><w:ilvl w:val="2"/><w:numId w:val="1"/></w:numPr>
    </w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="ListNumber">
    <w:name w:val="List Number"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>
    </w:pPr>
  </w:style>
</w:styles>"#;

const NUMBERING_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="1">
    <w:multiLevelType w:val="hybridMultilevel"/>
    <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="◦"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="▪"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="2160" w:hanging="360"/></w:pPr></w:lvl>
  </w:abstractNum>
  <w:abstractNum w:abstractNumId="2">
    <w:multiLevelType w:val="singleLevel"/>
    <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
  </w:abstractNum>
  <w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>
  <w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>
</w:numbering>"#;
