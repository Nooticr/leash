/**
 * @file Tree-sitter grammar for Leash, a workflow language for LLM agents.
 * @license MIT OR Apache-2.0
 *
 * The compiler (src/lexer.rs, src/parser.rs) is the reference. Leash has no
 * statement terminator: its parser is driven by keywords, and newlines are
 * not tokens. Most of its forms are sentences (`at most 20 calls to
 * crm.add_note`, `retry 1 then notify owner "..." then abort`), more than a
 * hundred of them. This grammar parses the structural forms precisely
 * (declarations, `let`, tasks, `if` / `for` / `match`, expressions, strings
 * with interpolation, types, patterns) and reads every other step or setting
 * as a `clause`: a run of words and values that ends at the end of its line.
 * The end of a line is told by an external scanner (src/scanner.c), which
 * does not end a line that the next one continues (`.map(...)`, `&&`,
 * `then`, `else`, ...).
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

// `tags*`, `id:2`: a name in the open part of an address.
const FORM_NAME = /[\p{L}_][\p{L}\p{N}_]*/;
const FORM_END = /\*|:[0-9]+/;

const PREC = {
  lambda: -1,
  or: 1,
  and: 2,
  compare: 3,
  or_else: 4,
  add: 5,
  multiply: 6,
  unary: 7,
  postfix: 8,
};

// Keywords that may still stand where a name is expected.
const SOFT_KEYWORDS = ['agent', 'workflow', 'task', 'type', 'tool', 'enum', 'trait', 'impl', 'fn', 'match'];

module.exports = grammar({
  name: 'leash',

  word: $ => $.identifier,

  externals: $ => [
    $._newline,
    $._string_content,
    $._block_string_content,
    $._error_sentinel,
  ],

  extras: $ => [/\s/, $.comment],

  supertypes: $ => [$._expression, $._type, $._pattern],

  conflicts: $ => [
    [$.field],
    [$.workflow_declaration, $._primary],
    [$.agent_declaration, $._primary],
    [$.visibility, $._clause_item],
    [$.visibility, $._named_so],
    [$.tool_declaration, $._primary],
    [$.type_declaration, $._primary],
    [$.enum_declaration, $._primary],
    [$.trait_declaration, $._primary],
    [$.impl_declaration, $._primary],
    [$.named_argument],
    [$.struct_expression, $._name],
    [$._primary, $._name],
    [$._mark, $._primary, $._name],
    [$._mark, $._name],
    [$._mark, $._primary],
    [$._clause_item, $.optional_type],
    [$.tool_declaration, $.arrow_binding, $.optional_type],
    [$.tool_declaration, $.arrow_binding],
    [$._pattern, $.variant_pattern],
    [$._type, $.generic_type],
    [$._primary, $._list_of],
    [$._list_of, $._name],
    [$._primary, $._list_of, $._type_name],
    [$._primary, $.struct_expression, $._type],
    [$._primary, $.struct_expression, $._type_name],
    [$.arrow_binding, $.optional_type],
    [$.arrow_binding, $._type_name],
    [$._primary, $._type_name],
    [$._clause_item, $._primary, $.match_expression],
    [$.parameter, $._primary, $.match_expression],
    [$._primary, $.match_expression],
    [$._clause_item, $._primary, $.task_expression],
    [$._clause_item, $._primary],
    [$._clause_item, $.for_expression],
    [$._primary, $.struct_expression],
    [$._primary, $.generic_type],
    [$._primary, $._type],
    [$._primary, $.field_name],
    [$.field_name, $.clause],
    [$.field_declaration],
    [$.assignment, $._clause_item],
    [$.task_expression],
    [$.task_expression, $._primary],
    [$.parameter, $._primary],
    [$.lambda_parameters, $._primary],
  ],

  rules: {
    source_file: $ => optional($._items),

    // Steps, settings and declarations, one after the other. A clause runs
    // to the end of its line (or to the `}` that closes its block); other
    // forms end where their syntax ends, and may share a line
    // (`price { input: "0.10" output: "0.50" }`).
    _items: $ => choice(
      seq(repeat1(choice($._separator, $._statement, seq($.clause, $._separator))), optional($.clause)),
      $.clause,
    ),

    _separator: $ => choice($._newline, ','),

    _statement: $ => choice(
      $.agent_declaration,
      $.workflow_declaration,
      $.function_declaration,
      $.type_declaration,
      $.enum_declaration,
      $.trait_declaration,
      $.impl_declaration,
      $.tool_declaration,
      $.let_statement,
      $.field,
      $.assignment,
      $.spread,
    ),

    // ----------------------------------------------------------------------
    // Declarations

    visibility: _ => choice('public', 'private'),

    agent_declaration: $ => prec.dynamic(10, seq(
      optional($.visibility),
      'agent',
      field('name', $._name),
      optional(field('parameters', $.parameters)),
      optional(seq(alias('from', $.identifier), field('from', $._name))),
      field('body', $.block),
    )),

    workflow_declaration: $ => prec.dynamic(10, seq(
      optional($.visibility),
      'workflow',
      field('name', choice($._name, alias(choice('public', 'private'), $.identifier))),
      optional(field('parameters', $.parameters)),
      optional(field('result', $.arrow_binding)),
      field('body', $.block),
    )),

    function_declaration: $ => prec.right(seq(
      optional($.visibility),
      'fn',
      field('name', $._name),
      optional(field('type_parameters', $.type_parameters)),
      field('parameters', $.parameters),
      optional(seq('->', field('result', $._type))),
      optional(choice(
        field('body', $.block),
        seq('=', field('body', $._expression)),
      )),
    )),

    type_declaration: $ => prec.dynamic(10, prec.right(seq(
      optional($.visibility),
      'type',
      field('name', $._type_name),
      optional(field('type_parameters', $.type_parameters)),
      choice(
        field('body', $.field_declaration_list),
        // `type Percent = Int { require it <= 100 else "..." }`
        seq('=', field('value', $.union_type), optional(field('body', $.requirement_list))),
        seq(
          alias('from', $.identifier),
          field('from', choice($.string, $.raw_string)),
          optional(seq('with', alias('defaults', $.identifier))),
        ),
      ),
    ))),

    union_type: $ => prec.left(seq($._type, repeat(seq('|', $._type)))),

    field_declaration_list: $ => seq(
      '{',
      repeat(choice(',', $.field_declaration, $.requirement, $.closing)),
      '}',
    ),

    requirement_list: $ => seq('{', repeat(choice(',', $.requirement)), '}'),

    // `require no other field`
    closing: $ => prec.right(seq(
      'require',
      field('word', $.identifier),
      field('word', $.identifier),
      field('word', $.identifier),
      optional(seq('else', field('reason', $.string))),
    )),

    // `require age >= 0 else "an age is 0 or more"`
    requirement: $ => seq(
      'require',
      field('condition', $._expression),
      'else',
      field('reason', $.string),
    ),

    // `body: Text untrusted pii(email)`
    field_declaration: $ => seq(
      // `"first-name": Text`
      field('name', choice($.field_name, alias('require', $.field_name), $.string)),
      ':',
      field('type', $._type),
      repeat(field('mark', $._mark)),
      // `gift: Bool = false`
      optional(seq('=', field('default', $._expression))),
    ),

    enum_declaration: $ => prec.dynamic(10, seq(
      optional($.visibility),
      'enum',
      field('name', $._type_name),
      optional(field('type_parameters', $.type_parameters)),
      field('body', $.enum_variant_list),
    )),

    enum_variant_list: $ => seq(
      '{',
      repeat(choice($._separator, $.enum_variant)),
      '}',
    ),

    enum_variant: $ => seq(
      field('name', $._type_name),
      optional(field('parameters', $.parameters)),
    ),

    trait_declaration: $ => prec.dynamic(10, seq(
      optional($.visibility),
      'trait',
      field('name', $._type_name),
      optional(field('type_parameters', $.type_parameters)),
      field('body', $.block),
    )),

    impl_declaration: $ => prec.dynamic(10, seq(
      optional($.visibility),
      'impl',
      optional(field('type_parameters', $.type_parameters)),
      field('trait', $._type),
      optional(seq('for', field('type', $._type))),
      field('body', $.block),
    )),

    // `tool find_contact(email: Text) -> Contact get "/contacts/{email}" "..."`
    tool_declaration: $ => prec.right(seq(
      'tool',
      field('name', $._name),
      optional(field('parameters', $.parameters)),
      optional(seq('->', field('result', $._type))),
      repeat($._clause_item),
    )),

    type_parameters: $ => seq(
      '<',
      sep1($.type_parameter, ','),
      optional(','),
      '>',
    ),

    type_parameter: $ => seq(
      field('name', $._type_name),
      optional(seq(':', sep1($._type, '+'))),
    ),

    parameters: $ => seq(
      '(',
      optional(seq(sep1($.parameter, ','), optional(','))),
      ')',
    ),

    parameter: $ => choice(
      $.self,
      seq(
        field('name', choice($.identifier, alias(choice(...SOFT_KEYWORDS), $.identifier))),
        optional(seq(':', field('type', $._type))),
        repeat(field('mark', $._mark)),
        // `size: Int as "page[size]" = 20`, `etag: Text as header "If-Match"`,
        // `lang: Text as cookie "lang"`
        optional(seq('as', optional(choice('query', 'header', 'cookie')), field('sent', $.string))),
        optional(seq('=', field('default', $._expression))),
      ),
    ),

    // `untrusted`, `pii(email)`, `spotlight datamark`
    _mark: $ => choice($.identifier, $.call_expression),

    // ----------------------------------------------------------------------
    // Statements

    let_statement: $ => seq(
      'let',
      field('pattern', choice($.identifier, $.tuple_pattern)),
      optional(seq(':', field('type', $._type))),
      '=',
      field('value', $._expression),
    ),

    // `goal: "..."`, `agent: worker`, `verdict: Text = task check { ... }`,
    // and the fields of a record value (`{ day: day, signups: count }`).
    field: $ => prec.dynamic(1, seq(
      field('name', $.field_name),
      ':',
      field('value', choice($._expression, $._complex_type)),
      optional(seq('=', field('default', $._expression))),
      // `remembers: customer(id) { language, visits: n + 1 }`
      optional(field('body', $.block)),
    )),

    field_name: $ => choice(
      $.identifier,
      $.type_identifier,
      alias(choice(...SOFT_KEYWORDS, 'let', 'for', 'in', 'if', 'else', 'public', 'private'), $.identifier),
    ),

    assignment: $ => prec.dynamic(1, seq(
      field('left', $._expression),
      field('operator', choice('=', '+=', '-=')),
      field('right', $._expression),
    )),

    // `{ ...doc, file: f }`
    spread: $ => seq('...', $._expression),

    // Any other step or setting: words and values up to the end of the line.
    // `notify owner "The note did not get there"`, `on fail { ... }`,
    // `owner approves crm.add_note within 24h`, `call find(x) -> who: Contact`.
    clause: $ => prec.right(seq(
      optional($.visibility),
      // `, else admin after 4h`: a policy line goes on after a comma.
      choice($._expression, alias('else', $.identifier)),
      repeat($._clause_item),
    )),

    _clause_item: $ => choice(
      $._expression,
      $.block,
      $.arrow_binding,
      $.type_annotation,
      alias(choice('in', 'for', 'else', 'let', 'public', 'private', ...SOFT_KEYWORDS), $.identifier),
      // `around if, match { ... }`: the word alone, for the kind of a step.
      prec(-1, prec.dynamic(-1, alias('if', $.identifier))),
      '=', '+=', '-=', '|', '=>', '!', '?', '*',
    ),

    type_annotation: $ => prec.right(seq(':', choice($._type, $._expression))),

    // `-> who: Contact`, `-> Text`, `-> notes: List<Text>`
    arrow_binding: $ => seq(
      '->',
      choice(
        field('type', $._type),
        field('name', $.identifier),
        // Typed, it is read before a record of that type (`-> ok: Approval { ... }`).
        prec.dynamic(4, seq(field('name', $.identifier), ':', field('type', $._type))),
        seq('(', sep1(field('name', $.identifier), ','), ')'),
      ),
    ),

    block: $ => seq('{', optional($._items), '}'),

    // ----------------------------------------------------------------------
    // Expressions

    _expression: $ => choice(
      $._primary,
      $.unary_expression,
      $.binary_expression,
    ),

    _primary: $ => choice(
      $.identifier,
      $.type_identifier,
      $.scoped_identifier,
      $.self,
      $.integer,
      $.decimal,
      $.amount,
      $.duration,
      $.percentage,
      $.boolean,
      $.none,
      $.string,
      $.block_string,
      $.raw_string,
      $.list,
      $.parenthesized_expression,
      $.tuple,
      $.field_expression,
      $.call_expression,
      $.struct_expression,
      $.block,
      $.if_expression,
      $.match_expression,
      $.for_expression,
      $.task_expression,
      // `task.done`, `tool.called`; `workflow main` in an `eval live`; an input
      // that is named `type`.
      alias(choice('task', 'tool', 'workflow', 'agent', 'type', 'enum', 'trait', 'impl', 'match'), $.identifier),
    ),

    unary_expression: $ => prec(PREC.unary, seq(
      field('operator', choice('!', '-')),
      field('operand', $._expression),
    )),

    binary_expression: $ => {
      const table = [
        [PREC.or, '||'],
        [PREC.and, '&&'],
        [PREC.compare, choice('==', '!=', '<', '>', '<=', '>=')],
        [PREC.add, choice('+', '-')],
        [PREC.multiply, choice('*', '/', '%')],
      ];
      return choice(
        ...table.map(([p, op]) => prec.left(p, seq(
          field('left', $._expression),
          // @ts-ignore
          field('operator', op),
          field('right', $._expression),
        ))),
        prec.right(PREC.or_else, seq(
          field('left', $._expression),
          field('operator', '??'),
          field('right', $._expression),
        )),
      );
    },

    field_expression: $ => prec(PREC.postfix, seq(
      field('value', choice($._primary, alias($._list_of, $.generic_type))),
      choice('.', '?.'),
      field('field', choice(
        alias($.identifier, $.field_identifier),
        alias($.type_identifier, $.field_identifier),
        alias($.integer, $.field_identifier),
        alias($.decimal, $.field_identifier),
        alias('*', $.field_identifier),
        // `person."first-name"`
        $.string,
      )),
    )),

    // `List<Rate>.from_json(text)`
    _list_of: $ => seq(field('name', $.type_identifier), '<', $._type, '>'),

    call_expression: $ => prec(PREC.postfix, seq(
      // A stage may be named so: `public(input: Json) { ... }`.
      field('function', choice($._primary, alias(choice('public', 'private'), $.identifier))),
      field('arguments', $.arguments),
    )),

    arguments: $ => seq(
      '(',
      repeat(seq(
        choice($._expression, $.named_argument, $.lambda),
        optional(','),
      )),
      ')',
    ),

    named_argument: $ => seq(
      field('name', $.field_name),
      ':',
      field('value', choice($._expression, $._complex_type, $._named_so)),
      repeat(field('mark', $._mark)),
      optional(seq('=', field('default', $._expression))),
    ),

    // `x => x.total`, `(lead, score) => ...`, `x => { let n = x.qty  n * 2 }`
    lambda: $ => prec.right(PREC.lambda, seq(
      field('parameters', choice($.identifier, $.lambda_parameters)),
      '=>',
      field('body', $._expression),
    )),

    lambda_parameters: $ => seq('(', sep1($.identifier, ','), ')'),

    struct_expression: $ => prec.dynamic(3, seq(
      field('name', choice($.type_identifier, $.scoped_identifier)),
      field('body', $.block),
    )),

    parenthesized_expression: $ => seq('(', $._expression, ')'),

    tuple: $ => seq('(', $._expression, repeat1(seq(',', $._expression)), optional(','), ')'),

    list: $ => seq(
      '[',
      repeat(seq(choice($._expression, $.spread, $.link, $._named_so), optional(','))),
      ']',
    ),

    // An agent may be named so: `for a in [open, private]`, `run ask(who: private)`.
    _named_so: $ => alias(choice('public', 'private'), $.identifier),

    // `triage -> [billing, tech]`: who may hand a task to whom.
    link: $ => seq(field('from', $._name), '->', field('to', $._primary)),

    if_expression: $ => prec.right(seq(
      'if',
      field('condition', $._expression),
      field('consequence', $.block),
      optional(seq('else', field('alternative', choice($.block, $.if_expression)))),
    )),

    for_expression: $ => seq(
      'for',
      field('pattern', choice($.identifier, $.tuple_pattern)),
      'in',
      field('value', $._expression),
      optional($.for_more),
      repeat($._for_modifier),
      field('body', $.block),
    ),

    // `for c in claims and each signal claim where c.case == id parallel 5 { ... }`
    for_more: $ => prec.right(seq(
      'and',
      'each',
      'signal',
      field('signal', $._name),
      optional(seq('where', field('condition', $._expression))),
      optional(seq('until', field('until', choice('once', $._expression)))),
    )),

    // `for f in fixes.ready limit 20 isolated as failed { ... }`,
    // `for x in xs parallel 3 { ... }`,
    // `for j in jobs.ready limit most - 1 where j.size > 2 { ... }`,
    // `for x in xs parallel (n / 2) isolated as lost trip most in all or 10% of all { ... }`
    _for_modifier: $ => choice(
      $.identifier,
      $.integer,
      $.decimal,
      $.duration,
      $.percentage,
      $.parenthesized_expression,
      // `limits.share%`
      seq('.', alias($.identifier, $.field_identifier)),
      '%',
      'in',
      seq('where', field('condition', $._expression)),
      seq('limit', field('limit', $._expression)),
    ),

    match_expression: $ => seq(
      'match',
      field('value', $._expression),
      field('body', $.match_block),
    ),

    match_block: $ => seq(
      '{',
      repeat(choice($._separator, $.match_arm)),
      '}',
    ),

    match_arm: $ => prec.right(seq(
      field('pattern', $._arm_patterns),
      optional(seq('if', field('guard', $._expression))),
      '=>',
      field('value', $._expression),
    )),

    _arm_patterns: $ => seq($._pattern, repeat(seq('|', $._pattern))),

    // `task research -> fact: Text { ... }`; in a test, `task sort returns "x"`.
    task_expression: $ => prec.dynamic(1, prec.right(seq(
      optional($.visibility),
      'task',
      field('name', $._name),
      optional(field('parameters', $.parameters)),
      optional(field('result', $.arrow_binding)),
      optional(field('body', $.block)),
    ))),

    // ----------------------------------------------------------------------
    // Patterns

    _pattern: $ => choice(
      $.wildcard_pattern,
      $.identifier,
      $.type_identifier,
      $.scoped_identifier,
      $.string,
      $.integer,
      $.negative_integer,
      $.boolean,
      $.none,
      $.tuple_pattern,
      $.variant_pattern,
    ),

    wildcard_pattern: _ => '_',

    negative_integer: $ => seq('-', $.integer),

    tuple_pattern: $ => seq('(', sep1($._pattern, ','), optional(','), ')'),

    variant_pattern: $ => seq(
      field('name', choice($.type_identifier, $.scoped_identifier, $.identifier)),
      '(',
      repeat(seq(choice($._pattern, $.field_pattern), optional(','))),
      ')',
    ),

    field_pattern: $ => seq(field('name', $.identifier), ':', $._pattern),

    // ----------------------------------------------------------------------
    // Types

    _type: $ => choice(
      $._type_name,
      $.scoped_identifier,
      $.self_type,
      $.string,
      $._complex_type,
    ),

    _complex_type: $ => choice(
      $.generic_type,
      $.optional_type,
      $.tuple_type,
    ),

    generic_type: $ => seq(
      field('name', choice($._type_name, $.scoped_identifier)),
      '<',
      sep1($._type, ','),
      '>',
    ),

    optional_type: $ => seq($._type, '?'),

    tuple_type: $ => seq('(', $._type, repeat1(seq(',', $._type)), ')'),

    _type_name: $ => choice($.type_identifier, alias($.identifier, $.type_identifier)),

    // ----------------------------------------------------------------------
    // Terminals

    _name: $ => choice($.identifier, $.type_identifier, $.scoped_identifier),

    scoped_identifier: $ => prec.left(seq(
      choice($.identifier, $.type_identifier, $.scoped_identifier),
      token.immediate('::'),
      choice($.identifier, $.type_identifier),
    )),

    identifier: _ => /[\p{Ll}\p{Lo}\p{Lt}\p{Lm}_][\p{L}\p{N}_]*/,

    type_identifier: _ => /\p{Lu}[\p{L}\p{N}_]*/,

    self: _ => 'self',

    self_type: _ => 'Self',

    boolean: _ => choice('true', 'false'),

    none: _ => 'none',

    integer: _ => /\d+/,

    // `0.87`, `6.02e23`, `1e-9`.
    decimal: _ => /\d+(\.\d+([eE][+-]?\d+)?|[eE][+-]?\d+)/,

    // `18.50 EUR`, `1500 JPY`: an amount and its currency
    amount: _ => /\d+(\.\d+)? +[A-Z][A-Z][A-Z]/,

    // `90%`, in an eval's `at least 90%` or a `sample 10%`
    percentage: _ => /\d+%/,

    // `30m`, `48h`, `90d`, `2s`
    duration: _ => /\d+[a-zA-Z]+(\d+[a-zA-Z]+)*/,

    string: $ => seq(
      '"',
      repeat(choice(
        alias($._string_content, $.string_content),
        $.escape_sequence,
        $.interpolation,
      )),
      '"',
    ),

    // `r"\d{4}"`, `r"""..."""`: a raw text, read as written: no escape, no value.
    raw_string: _ => token(choice(
      seq('r"""', /([^"]|"[^"]|""[^"])*/, '"""'),
      seq('r"', /[^"\n]*/, '"'),
    )),

    // Three quotes open a text of several lines, closed by three.
    block_string: $ => seq(
      '"""',
      repeat(choice(
        alias($._block_string_content, $.string_content),
        $.escape_sequence,
        $.interpolation,
      )),
      '"""',
    ),

    escape_sequence: _ => token.immediate(/\\(u\{[0-9a-fA-F]+\}|.)/),

    interpolation: $ => choice(
      seq('{', $._expression, '}'),
      seq('{', $.address_form),
    ),

    // What an address leaves open, up to its `}`: `{+path}`, `{?q,tags*}`,
    // `{/folders*}`, `{id:2}`.
    address_form: _ => token.immediate(seq(
      choice(
        seq(/[+#.\/;?&]/, FORM_NAME, optional(FORM_END), repeat(seq(',', FORM_NAME, optional(FORM_END)))),
        seq(FORM_NAME, FORM_END, repeat(seq(',', FORM_NAME, optional(FORM_END)))),
        seq(FORM_NAME, repeat1(seq(',', FORM_NAME, optional(FORM_END)))),
      ),
      '}',
    )),

    // `///` comments document what follows; `//` comments say anything.
    comment: _ => token(seq('//', /[^\n]*/)),
  },
});

/**
 * @param {RuleOrLiteral} rule
 * @param {RuleOrLiteral} separator
 */
function sep1(rule, separator) {
  return seq(rule, repeat(seq(separator, rule)));
}
