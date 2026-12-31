pub mod folding;
pub mod highlight;
pub mod selection;
pub mod symbols;

use std::collections::HashMap;
use ride_core::Language;
use tree_sitter::{InputEdit, Parser, Point, Tree};

use crate::HighlightSpan;

pub use folding::{FoldKind, FoldRange, compute_fold_ranges};
pub use highlight::highlight_document_ast;
pub use selection::{
    expand_selection, expand_selection_lines, shrink_selection, shrink_selection_lines,
};
pub use symbols::{SymbolKind, SyntaxSymbol, extract_symbols};

/// 0-indexed line and byte-column position within a source buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextPoint {
    pub line: usize,
    pub column: usize,
}

impl TextPoint {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }

    pub(crate) fn to_ts_point(self) -> Point {
        Point::new(self.line, self.column)
    }
}

/// Describes an edit to a source buffer for Tree-sitter incremental re-parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: TextPoint,
    pub old_end_position: TextPoint,
    pub new_end_position: TextPoint,
}

impl TextEdit {
    /// Builds a `TextEdit` from a byte range in `old_source` replaced by `new_text`.
    pub fn from_byte_range(
        old_source: &str,
        start_byte: usize,
        old_end_byte: usize,
        new_text: &str,
    ) -> Self {
        let start_byte = clamp_char_boundary(old_source, start_byte);
        let old_end_byte = clamp_char_boundary(old_source, old_end_byte).max(start_byte);
        let start_position = byte_to_point(old_source, start_byte);
        let old_end_position = byte_to_point(old_source, old_end_byte);
        let new_end_byte = start_byte + new_text.len();
        let new_end_position = advance_point(start_position, new_text);

        Self {
            start_byte,
            old_end_byte,
            new_end_byte,
            start_position,
            old_end_position,
            new_end_position,
        }
    }

    pub(crate) fn to_ts_input_edit(self) -> InputEdit {
        InputEdit {
            start_byte: self.start_byte,
            old_end_byte: self.old_end_byte,
            new_end_byte: self.new_end_byte,
            start_position: self.start_position.to_ts_point(),
            old_end_position: self.old_end_position.to_ts_point(),
            new_end_position: self.new_end_position.to_ts_point(),
        }
    }
}

/// Returns `true` if `lang` has a compiled Tree-sitter grammar in `ride-syntax`.
pub fn has_tree_sitter_grammar(lang: Language) -> bool {
    ts_language_for(lang).is_some()
}

/// Returns the Tree-sitter `Language` grammar for supported languages.
pub(crate) fn ts_language_for(lang: Language) -> Option<tree_sitter::Language> {
    match lang {
        Language::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        Language::Python => Some(tree_sitter_python::LANGUAGE.into()),
        Language::JavaScript => Some(tree_sitter_javascript::LANGUAGE.into()),
        Language::TypeScript => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        Language::Json => Some(tree_sitter_json::LANGUAGE.into()),
        Language::C => Some(tree_sitter_c::LANGUAGE.into()),
        Language::Html => Some(tree_sitter_html::LANGUAGE.into()),
        Language::Css => Some(tree_sitter_css::LANGUAGE.into()),
        _ => None,
    }
}

pub(crate) fn new_parser_for(lang: Language) -> Option<Parser> {
    let ts_lang = ts_language_for(lang)?;
    let mut parser = Parser::new();
    parser.set_language(&ts_lang).ok()?;
    Some(parser)
}

/// Converts a byte offset in `source` to a 0-indexed `(line, column)` `TextPoint`.
pub fn byte_to_point(source: &str, byte_offset: usize) -> TextPoint {
    let clamped = clamp_char_boundary(source, byte_offset);
    let prefix = &source[..clamped];
    let mut line = 0usize;
    let mut last_nl = 0usize;
    for (idx, b) in prefix.bytes().enumerate() {
        if b == b'\n' {
            line += 1;
            last_nl = idx + 1;
        }
    }
    TextPoint::new(line, clamped - last_nl)
}

/// Converts a 0-indexed `TextPoint` to a clamped byte offset in `source`.
pub fn point_to_byte(source: &str, point: TextPoint) -> usize {
    let mut current_line = 0usize;
    let mut line_start = 0usize;
    let bytes = source.as_bytes();
    let n = bytes.len();

    while current_line < point.line && line_start < n {
        if let Some(rel) = source[line_start..].find('\n') {
            line_start += rel + 1;
            current_line += 1;
        } else {
            return n;
        }
    }

    let line_end = source[line_start..]
        .find('\n')
        .map_or(n, |rel| line_start + rel);
    let target = (line_start + point.column).min(line_end);
    clamp_char_boundary(source, target)
}

pub(crate) fn clamp_char_boundary(source: &str, offset: usize) -> usize {
    let mut idx = offset.min(source.len());
    while idx > 0 && !source.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn advance_point(start: TextPoint, text: &str) -> TextPoint {
    let mut line = start.line;
    let mut column = start.column;
    for b in text.bytes() {
        if b == b'\n' {
            line += 1;
            column = 0;
        } else {
            column += 1;
        }
    }
    TextPoint::new(line, column)
}

/// Parsed syntax tree for a single buffer, supporting incremental edits and AST queries.
///
/// For languages without a Tree-sitter grammar, `SyntaxTree` still stores the source text
/// and language and gracefully delegates highlighting, folding, selection, and symbols to
/// the fallback engines.
#[derive(Debug, Clone)]
pub struct SyntaxTree {
    language: Language,
    source: String,
    tree: Option<Tree>,
}

impl SyntaxTree {
    /// Parses `source` from scratch for `language`.
    pub fn parse(source: &str, language: Language) -> Self {
        let tree = new_parser_for(language).and_then(|mut p| p.parse(source, None));
        Self {
            language,
            source: source.to_string(),
            tree,
        }
    }

    /// Incrementally updates this tree given a `TextEdit` and the updated full buffer text.
    pub fn apply_edit(&mut self, edit: &TextEdit, new_source: &str) {
        if let Some(mut parser) = new_parser_for(self.language) {
            if let Some(old_tree) = self.tree.as_mut() {
                old_tree.edit(&edit.to_ts_input_edit());
            }
            self.tree = parser.parse(new_source, self.tree.as_ref());
        } else {
            self.tree = None;
        }
        self.source.clear();
        self.source.push_str(new_source);
    }

    /// Returns the buffer's `Language`.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Returns the current buffer source text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns `true` if a Tree-sitter AST is available for this buffer.
    pub fn has_ast(&self) -> bool {
        self.tree.is_some()
    }

    /// Returns `true` if the parsed AST contains syntax errors.
    pub fn has_errors(&self) -> bool {
        self.tree
            .as_ref()
            .is_some_and(|t| t.root_node().has_error())
    }

    /// Returns the root node kind (e.g. `"source_file"`, `"module"`, `"program"`), if parsed.
    pub fn root_kind(&self) -> Option<&'static str> {
        self.tree.as_ref().map(|t| t.root_node().kind())
    }

    /// Returns a reference to the underlying Tree-sitter `Tree`, if available.
    pub fn raw_tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Returns byte ranges whose syntactic structure changed between `old` and `self`.
    pub fn changed_ranges(&self, old: &SyntaxTree) -> Vec<(usize, usize)> {
        match (&old.tree, &self.tree) {
            (Some(old_t), Some(new_t)) => old_t
                .changed_ranges(new_t)
                .map(|r| (r.start_byte, r.end_byte))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Highlights every line of the buffer using the AST (or fallback lexer).
    pub fn highlight_lines(&self) -> Vec<Vec<HighlightSpan>> {
        if let Some(tree) = &self.tree {
            highlight::highlight_tree_lines(tree, &self.source, self.language)
        } else {
            let lines: Vec<&str> = split_lines_preserving_empty(&self.source);
            crate::highlight_document_lexer(&lines, self.language)
        }
    }

    /// Computes code folding ranges for the buffer using the AST (or fallback).
    pub fn fold_ranges(&self) -> Vec<FoldRange> {
        if let Some(tree) = &self.tree {
            folding::compute_fold_ranges_from_tree(tree, &self.source, self.language)
        } else {
            folding::compute_fold_ranges_fallback(&self.source, self.language)
        }
    }

    /// Expands a byte selection `(start_byte, end_byte)` to the next enclosing AST node.
    pub fn expand_selection(&self, start_byte: usize, end_byte: usize) -> Option<(usize, usize)> {
        if let Some(tree) = &self.tree {
            selection::expand_selection_in_tree(tree, &self.source, start_byte, end_byte)
        } else {
            selection::expand_selection_fallback(&self.source, start_byte, end_byte)
        }
    }

    /// Shrinks a byte selection `(start_byte, end_byte)` to a nested AST child node.
    pub fn shrink_selection(&self, start_byte: usize, end_byte: usize) -> Option<(usize, usize)> {
        if let Some(tree) = &self.tree {
            selection::shrink_selection_in_tree(tree, &self.source, start_byte, end_byte)
        } else {
            selection::shrink_selection_fallback(&self.source, start_byte, end_byte)
        }
    }

    /// Expands a `(start, end)` line/column selection to the next enclosing AST node.
    pub fn expand_selection_lines(
        &self,
        start: TextPoint,
        end: TextPoint,
    ) -> Option<(TextPoint, TextPoint)> {
        let start_b = point_to_byte(&self.source, start);
        let end_b = point_to_byte(&self.source, end);
        let (ns, ne) = self.expand_selection(start_b, end_b)?;
        Some((byte_to_point(&self.source, ns), byte_to_point(&self.source, ne)))
    }

    /// Shrinks a `(start, end)` line/column selection to a nested AST child node.
    pub fn shrink_selection_lines(
        &self,
        start: TextPoint,
        end: TextPoint,
    ) -> Option<(TextPoint, TextPoint)> {
        let start_b = point_to_byte(&self.source, start);
        let end_b = point_to_byte(&self.source, end);
        let (ns, ne) = self.shrink_selection(start_b, end_b)?;
        Some((byte_to_point(&self.source, ns), byte_to_point(&self.source, ne)))
    }

    /// Extracts document outline symbols from the buffer.
    pub fn extract_symbols(&self) -> Vec<SyntaxSymbol> {
        if let Some(tree) = &self.tree {
            symbols::extract_symbols_from_tree(tree, &self.source, self.language)
        } else {
            symbols::extract_symbols_fallback(&self.source, self.language)
        }
    }
}

/// Reusable Tree-sitter AST engine that caches configured `Parser` instances per language
/// and performs fast incremental re-parsing across edits.
#[derive(Default)]
pub struct AstEngine {
    parsers: HashMap<Language, Parser>,
}

impl AstEngine {
    pub fn new() -> Self {
        Self {
            parsers: HashMap::new(),
        }
    }

    /// Returns `true` if `lang` is backed by a Tree-sitter grammar.
    pub fn supports(lang: Language) -> bool {
        has_tree_sitter_grammar(lang)
    }

    fn parser_mut(&mut self, lang: Language) -> Option<&mut Parser> {
        if !has_tree_sitter_grammar(lang) {
            return None;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.parsers.entry(lang) {
            let parser = new_parser_for(lang)?;
            e.insert(parser);
        }
        self.parsers.get_mut(&lang)
    }

    /// Parses `source` into a `SyntaxTree`.
    pub fn parse(&mut self, source: &str, lang: Language) -> SyntaxTree {
        let tree = self
            .parser_mut(lang)
            .and_then(|parser| parser.parse(source, None));
        SyntaxTree {
            language: lang,
            source: source.to_string(),
            tree,
        }
    }

    /// Incrementally re-parses `syntax_tree` using `edit` and `new_source`.
    pub fn reparse(&mut self, syntax_tree: &mut SyntaxTree, edit: &TextEdit, new_source: &str) {
        let lang = syntax_tree.language;
        if let Some(parser) = self.parser_mut(lang) {
            if let Some(old_tree) = syntax_tree.tree.as_mut() {
                old_tree.edit(&edit.to_ts_input_edit());
            }
            syntax_tree.tree = parser.parse(new_source, syntax_tree.tree.as_ref());
        } else {
            syntax_tree.tree = None;
        }
        syntax_tree.source.clear();
        syntax_tree.source.push_str(new_source);
    }

    /// Fully re-parses `syntax_tree` from scratch with `new_source`.
    pub fn reparse_full(&mut self, syntax_tree: &mut SyntaxTree, new_source: &str) {
        let lang = syntax_tree.language;
        syntax_tree.tree = self
            .parser_mut(lang)
            .and_then(|parser| parser.parse(new_source, None));
        syntax_tree.source.clear();
        syntax_tree.source.push_str(new_source);
    }
}

pub(crate) fn split_lines_preserving_empty(source: &str) -> Vec<&str> {
    if source.is_empty() {
        return Vec::new();
    }
    source
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}
