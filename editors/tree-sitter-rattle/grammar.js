/**
 * Rattle: tree-sitter-rust, plus Rattle's contracts and ghost items.
 *
 * Text inside a contract's braces is AnTT. It is one `antt` node, nested braces and all, which
 * `queries/injections.scm` hands to the AnTT grammar.
 *
 * TREE_SITTER_RUST names the folder of tree-sitter-rust to extend (scripts/install-nvim.sh sets it).
 */

const rust = require((process.env.TREE_SITTER_RUST || 'tree-sitter-rust') + '/grammar');

// As tree-sitter-rust has them.
const PREC = { unary: 12 };

function sepBy1(sep, rule) {
  return seq(rule, repeat(seq(sep, rule)));
}

module.exports = grammar(rust, {
  name: 'rattle',


  rules: {
    // `requires { P }`, `ensures name { Q }`, `total_if { .. }` and the like, before the body.
    function_item: ($, original) => seq(
      optional($.visibility_modifier),
      optional($.function_modifiers),
      'fn',
      field('name', choice($.identifier, $.metavariable)),
      field('type_parameters', optional($.type_parameters)),
      field('parameters', $.parameters),
      optional(seq('->', field('return_type', $._type))),
      optional($.where_clause),
      repeat($.contract_clause),
      field('body', $.block),
    ),

    function_signature_item: $ => seq(
      optional($.visibility_modifier),
      optional($.function_modifiers),
      'fn',
      field('name', choice($.identifier, $.metavariable)),
      field('type_parameters', optional($.type_parameters)),
      field('parameters', $.parameters),
      optional(seq('->', field('return_type', $._type))),
      optional($.where_clause),
      repeat($.contract_clause),
      ';',
    ),

    // `<level l, T>`: Rattle's level parameters, beside Rust's.
    type_parameters: $ => prec(1, seq(
      '<',
      sepBy1(',', seq(
        repeat($.attribute_item),
        choice(
          $.metavariable,
          $.type_parameter,
          $.lifetime_parameter,
          $.const_parameter,
          $.level_parameter,
        ),
      )),
      optional(','),
      '>',
    )),

    level_parameter: $ => seq('level', field('name', $.identifier)),

    // `where l >= 1`: a bound on a level, beside Rust's predicates.
    where_clause: $ => prec.right(seq(
      'where',
      optional(seq(
        sepBy1(',', choice($.where_predicate, $.level_bound)),
        optional(','),
      )),
    )),

    level_bound: $ => seq(
      field('level', $.identifier),
      choice('>=', '>', '<=', '<', '=='),
      field('bound', choice($.integer_literal, $.identifier)),
    ),

    function_modifiers: $ => repeat1(choice('async', 'default', 'const', 'unsafe', 'final', $.extern_modifier)),

    // `&pin mut T`
    reference_type: $ => seq(
      '&',
      optional($.lifetime),
      optional('pin'),
      optional($.mutable_specifier),
      field('type', $._type),
    ),

    reference_expression: $ => prec(PREC.unary, seq(
      '&',
      choice(
        seq('raw', choice('const', $.mutable_specifier)),
        seq(optional('pin'), optional($.mutable_specifier)),
      ),
      field('value', $._expression),
    )),

    contract_clause: $ => choice(
      seq(
        field('kind', alias($.identifier, $.clause_keyword)),
        optional(field('name', $.identifier)),
        $.antt_block,
      ),
      // `logic l`, which names the level that the clauses' logic is at.
      seq(field('kind', alias('logic', $.clause_keyword)), field('name', $.identifier)),
    ),

    // A struct's ghost field: `ghost even: { n % 2 ≡ 0 },`
    field_declaration: ($, original) => choice(
      original,
      seq('ghost', field('name', $._field_identifier), ':', $.antt_block),
    ),

    _declaration_statement: ($, original) => choice(original, $.ghost_item, $.ghost_member, $.prove_statement),

    // `ghost { from .. use .. };`, an impl's `ghost Value = { ℕ };`, and a trait's
    // `ghost holds: { Self → Type 0 };`, with a default after `=`.
    ghost_item: $ => seq(
      'ghost',
      optional(seq(
        field('name', $.identifier),
        optional(seq(':', field('type', $.antt_block))),
        '=',
      )),
      $.antt_block,
      ';',
    ),
    ghost_member: $ => seq('ghost', field('name', $.identifier), ':', field('type', $.antt_block), ';'),

    // `prove! { P };`
    prove_statement: $ => seq('prove', '!', $.antt_block, ';'),

    antt_block: $ => seq('{', optional(alias($._antt_body, $.antt)), '}'),
    _antt_body: $ => repeat1(choice(/[^{}]+/, seq('{', optional($._antt_body), '}'))),
  },
});
