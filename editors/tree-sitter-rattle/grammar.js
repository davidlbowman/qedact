const rust = require((process.env.TREE_SITTER_RUST || 'tree-sitter-rust') + '/grammar');

const PREC = { unary: 12 };

function sepBy1(sep, rule) {
  return seq(rule, repeat(seq(sep, rule)));
}

module.exports = grammar(rust, {
  name: 'rattle',

  rules: {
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
      seq(field('kind', alias('logic', $.clause_keyword)), field('name', $.identifier)),
    ),

    field_declaration: ($, original) => choice(
      original,
      seq('ghost', field('name', $._field_identifier), ':', $.antt_block),
    ),

    _declaration_statement: ($, original) => choice(original, $.ghost_item, $.ghost_member, $.prove_statement),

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

    prove_statement: $ => seq('prove', '!', $.antt_block, ';'),

    antt_block: $ => seq('{', optional(alias($._antt_body, $.antt)), '}'),
    _antt_body: $ => repeat1(choice(/[^{}]+/, seq('{', optional($._antt_body), '}'))),
  },
});
