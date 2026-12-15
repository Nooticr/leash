// External scanner for Leash.
//
// - `_newline`: the end of a line that ends a clause. A line the next one
//   continues is not ended: when the next line begins with `.`, `?`, `&&`,
//   `||`, `|`, an operator, `->`, `=>`, `,`, `)`, `]`, `}`, `then` or `else`.
// - `_string_content` / `_block_string_content`: the text of a string, up to
//   a `"` (or `"""`), an escape, or a `{` that opens a value. As in the
//   compiler, a brace that cannot open a value is text: `{}`, `{ }`, and a
//   JSON key (`{"for": ...}`), which runs to its closing brace.

#include "tree_sitter/parser.h"

#include <stdbool.h>
#include <stdint.h>
#include <string.h>

enum TokenType {
  NEWLINE,
  STRING_CONTENT,
  BLOCK_STRING_CONTENT,
  ERROR_SENTINEL,
};

void *tree_sitter_leash_external_scanner_create(void) { return NULL; }
void tree_sitter_leash_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_leash_external_scanner_serialize(void *payload, char *buffer) {
  (void)payload;
  (void)buffer;
  return 0;
}
void tree_sitter_leash_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
  (void)payload;
  (void)buffer;
  (void)length;
}

static inline void advance(TSLexer *lexer) { lexer->advance(lexer, false); }
static inline void skip(TSLexer *lexer) { lexer->advance(lexer, true); }

static bool is_word_char(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' ||
         c > 127;
}

static bool is_space(int32_t c) { return c == ' ' || c == '\t' || c == '\r' || c == '\f' || c == '\v'; }

// After the end of a line: whether what comes next continues it. The lexer
// stands on the first character of the next token.
static bool continues(TSLexer *lexer) {
  int32_t c = lexer->lookahead;
  switch (c) {
    case '.':
      advance(lexer);
      return lexer->lookahead != '.';  // `...spread` begins a new item
    case '?':
    case '&':
    case '|':
    case '+':
    case '*':
    case '%':
    case '/':
    case '=':
    case '<':
    case '>':
    case ':':
    case ',':
    case ')':
    case ']':
    case '}':
      return true;
    case '!':
      advance(lexer);
      return lexer->lookahead == '=';
    case '-':
      advance(lexer);
      // `-1 => ...` begins an arm; `- x`, `-> x` go on.
      return !(lexer->lookahead >= '0' && lexer->lookahead <= '9');
    default:
      break;
  }
  if (c == 't' || c == 'e') {
    char word[6];
    unsigned n = 0;
    while (is_word_char(lexer->lookahead)) {
      if (n >= 5) return false;
      word[n++] = (char)lexer->lookahead;
      advance(lexer);
    }
    word[n] = 0;
    return strcmp(word, "then") == 0 || strcmp(word, "else") == 0;
  }
  return false;
}

static bool scan_newline(TSLexer *lexer) {
  while (is_space(lexer->lookahead)) skip(lexer);
  if (lexer->lookahead != '\n') return false;
  // Take the line ends and the blank space after them, up to the next token
  // or comment.
  while (lexer->lookahead == '\n' || is_space(lexer->lookahead)) skip(lexer);
  // The token itself is empty: the space before it is skipped.
  lexer->result_symbol = NEWLINE;
  lexer->mark_end(lexer);
  // Look past comments for the first token of the next line.
  for (;;) {
    while (lexer->lookahead == '\n' || is_space(lexer->lookahead)) advance(lexer);
    if (lexer->lookahead == '/') {
      advance(lexer);
      if (lexer->lookahead != '/') return false;  // a `/` operator continues the line
      while (lexer->lookahead != '\n' && !lexer->eof(lexer)) advance(lexer);
      continue;
    }
    break;
  }
  if (lexer->eof(lexer)) return true;
  return !continues(lexer);
}

// Inside a JSON-like `{` ... `}` of a string: up to its closing brace,
// past any text inside. False when a line ends first.
static bool skip_braced(TSLexer *lexer, int depth) {
  while (!lexer->eof(lexer)) {
    int32_t c = lexer->lookahead;
    if (c == '\n') return false;
    if (c == '"') {
      advance(lexer);
      while (!lexer->eof(lexer) && lexer->lookahead != '"' && lexer->lookahead != '\n') {
        if (lexer->lookahead == '\\') advance(lexer);
        advance(lexer);
      }
      if (lexer->lookahead != '"') return false;
      advance(lexer);
      continue;
    }
    advance(lexer);
    if (c == '{') depth++;
    if (c == '}' && --depth == 0) return true;
  }
  return false;
}

// At a `{` that begins the token: whether it is a brace of the text, as
// the compiler reads it, rather than the start of a value. When it is, the
// lexer has consumed it (and, for a JSON object on one line, the object) and
// the token's end is marked after it.
static bool literal_brace(TSLexer *lexer) {
  advance(lexer);  // the `{`
  // Blank space after the brace, written or escaped (`\n`, `\t`).
  for (;;) {
    int32_t c = lexer->lookahead;
    if (c == ' ' || c == '\t' || c == '\n' || c == '\r') {
      advance(lexer);
      continue;
    }
    if (c == '\\') {
      lexer->mark_end(lexer);
      advance(lexer);
      int32_t e = lexer->lookahead;
      if (e == 'n' || e == 't') {
        advance(lexer);
        continue;
      }
      if (e != '"') return false;
      // `{\"key\": ...}`: a JSON key written with escaped quotes. Only the
      // brace is set apart; the rest is read as usual.
      advance(lexer);
      while (!lexer->eof(lexer) && lexer->lookahead != '\\' && lexer->lookahead != '"' &&
             lexer->lookahead != '\n')
        advance(lexer);
      if (lexer->lookahead != '\\') return false;
      advance(lexer);
      if (lexer->lookahead != '"') return false;
      advance(lexer);
      while (is_space(lexer->lookahead)) advance(lexer);
      return lexer->lookahead == ':';
    }
    break;
  }
  lexer->mark_end(lexer);
  if (lexer->lookahead == '}' || lexer->eof(lexer)) return true;  // `{}`, `{ }`
  if (lexer->lookahead != '"') return false;
  // `{"key": ...}`: a JSON object, text up to its closing brace.
  advance(lexer);
  while (!lexer->eof(lexer) && lexer->lookahead != '"' && lexer->lookahead != '\n') {
    if (lexer->lookahead == '\\') advance(lexer);
    advance(lexer);
  }
  bool closed = lexer->lookahead == '"';
  if (closed) advance(lexer);
  while (is_space(lexer->lookahead)) advance(lexer);
  if (closed && lexer->lookahead == ':') {
    if (skip_braced(lexer, 1)) lexer->mark_end(lexer);
    return true;
  }
  // `"{"a" + b}"`: a value holding a text, closed on its line. Otherwise
  // the quote after the brace ends the string, and the brace is text.
  return !(closed && skip_braced(lexer, 1));
}

static bool scan_string_content(TSLexer *lexer, bool block, enum TokenType symbol) {
  bool has_content = false;
  lexer->result_symbol = symbol;
  for (;;) {
    lexer->mark_end(lexer);
    int32_t c = lexer->lookahead;
    if (lexer->eof(lexer)) return has_content;
    if (c == '\\') return has_content;
    if (c == '"') {
      if (!block) return has_content;
      // One or two quotes inside a block string are text.
      advance(lexer);
      if (lexer->lookahead == '"') {
        advance(lexer);
        if (lexer->lookahead == '"') return has_content;
      }
      has_content = true;
      continue;
    }
    if (c == '{') {
      // The text before a brace is a token of its own; the brace is looked
      // at when it begins one.
      if (has_content) return true;
      return literal_brace(lexer);
    }
    advance(lexer);
    has_content = true;
  }
}

bool tree_sitter_leash_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid_symbols) {
  (void)payload;
  if (valid_symbols[ERROR_SENTINEL]) return false;
  if (valid_symbols[STRING_CONTENT]) return scan_string_content(lexer, false, STRING_CONTENT);
  if (valid_symbols[BLOCK_STRING_CONTENT]) return scan_string_content(lexer, true, BLOCK_STRING_CONTENT);
  if (valid_symbols[NEWLINE]) return scan_newline(lexer);
  return false;
}
