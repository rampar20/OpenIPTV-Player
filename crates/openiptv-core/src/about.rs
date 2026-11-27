//! What the About screens say, so every platform says the same thing. The words are in
//! `about.md`, and each platform adds its own licences. The number comes from the workspace
//! `Cargo.toml`, which also versions the Android app and Linux packages.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Alpha while features still change and few devices are tested, then Beta, then none.
pub const STAGE: &str = "Alpha";

const PAGE: &str = include_str!("about.md");
const PAGE_FR: &str = include_str!("about.fr.md");
const PAGE_ES: &str = include_str!("about.es.md");

pub fn version_label() -> String {
    version_label_in(crate::i18n::language())
}

/// `version_label` in a language other than the one this app shows, as the hub's pages do.
pub fn version_label_in(language: crate::i18n::Language) -> String {
    let template = crate::i18n::tr_in(language, "Version {version} {stage}");
    crate::i18n::fill(template, &[("version", &VERSION), ("stage", &crate::i18n::tr_in(language, STAGE))])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// 1 is the largest.
    Heading(u8),
    Paragraph,
    Bullet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub spans: Vec<Span>,
}

/// The About page, ending with this platform's licences.
pub fn page(licences: &str) -> Vec<Block> {
    let page = match crate::i18n::language() {
        crate::i18n::Language::English => PAGE,
        crate::i18n::Language::French => PAGE_FR,
        crate::i18n::Language::Spanish => PAGE_ES,
    };
    parse(&format!("{}\n\n{licences}", page.replace("{version}", &version_label())))
}

/// A release's notes, in the same little Markdown. Code marks are dropped.
pub fn notes(text: &str) -> Vec<Block> {
    parse(&text.replace('`', ""))
}

fn flush(paragraph: &mut Vec<&str>, blocks: &mut Vec<Block>) {
    if !paragraph.is_empty() {
        blocks.push(Block { kind: BlockKind::Paragraph, spans: spans(&paragraph.join(" ")) });
        paragraph.clear();
    }
}

/// The little Markdown the About page needs: `#` headings, `-` bullets, paragraphs, and
/// `**bold**`. Anything else shows as written.
fn parse(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim) {
        let hashes = line.chars().take_while(|ch| *ch == '#').count();
        let heading = (1..=3).contains(&hashes).then(|| line[hashes..].strip_prefix(' ')).flatten();
        let bullet = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        if let Some(title) = heading {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block { kind: BlockKind::Heading(hashes as u8), spans: spans(title.trim()) });
        } else if let Some(item) = bullet {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block { kind: BlockKind::Bullet, spans: spans(item.trim()) });
        } else if line.is_empty() {
            flush(&mut paragraph, &mut blocks);
        } else {
            paragraph.push(line);
        }
    }
    flush(&mut paragraph, &mut blocks);
    blocks
}

fn spans(text: &str) -> Vec<Span> {
    let parts: Vec<&str> = text.split("**").collect();
    // An even count means a `**` with no partner, so it is just text.
    if parts.len().is_multiple_of(2) {
        return vec![Span { text: text.to_string(), bold: false }];
    }
    parts
        .iter()
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(index, part)| Span { text: part.to_string(), bold: index % 2 == 1 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(block: &Block) -> String {
        block.spans.iter().map(|span| span.text.as_str()).collect()
    }

    #[test]
    fn the_label_gives_the_number_and_stage() {
        assert_eq!(version_label(), format!("Version {} Alpha", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn the_page_fills_in_the_version_and_ends_with_the_licences() {
        let blocks = page("Uses **this**.");
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert!(blocks.iter().any(|block| plain(block) == version_label()));
        assert!(!blocks.iter().any(|block| plain(block).contains('{')));
        assert_eq!(plain(blocks.last().unwrap()), "Uses this.");
    }

    #[test]
    fn headings_bullets_and_paragraphs_are_told_apart() {
        let blocks = parse("# One\n## Two\n\nFirst line\nsame paragraph.\n\n- A\n* B\n#hashtag\n#### Four");
        let kinds: Vec<BlockKind> = blocks.iter().map(|block| block.kind).collect();
        assert_eq!(
            kinds,
            vec![BlockKind::Heading(1), BlockKind::Heading(2), BlockKind::Paragraph, BlockKind::Bullet, BlockKind::Bullet, BlockKind::Paragraph]
        );
        assert_eq!(plain(&blocks[2]), "First line same paragraph.");
        assert_eq!(plain(&blocks[5]), "#hashtag #### Four");
    }

    #[test]
    fn bold_needs_both_marks() {
        let bold = spans("a **b** c");
        assert_eq!(bold.len(), 3);
        assert!(bold[1].bold && !bold[0].bold && bold[1].text == "b");
        assert_eq!(spans("a ** b"), vec![Span { text: "a ** b".into(), bold: false }]);
    }
}
