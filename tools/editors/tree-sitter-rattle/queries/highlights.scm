; inherits: rust

(clause_keyword) @keyword.modifier
(contract_clause name: (identifier) @label)
"ghost" @keyword.modifier
(ghost_item name: (identifier) @type.definition)
(field_declaration "ghost" name: (field_identifier) @property)
(prove_statement "prove" @function.macro "!" @function.macro)
(antt_block "{" @punctuation.special "}" @punctuation.special)
(ghost_member name: (identifier) @property)
(level_parameter "level" @keyword.modifier name: (identifier) @type.parameter)
"pin" @keyword.modifier
"final" @keyword.modifier
