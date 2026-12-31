use super::super::makefile::MAKE_EXPAND_MAX_BYTES;
use super::*;

#[test]
fn makefile_comments_and_escapes() {
    let make = lexer("makefile");
    assert_eq!(
        tokens_of(&make, "# comment"),
        vec![(TokenKind::Comment, "# comment".to_string())]
    );
    assert_eq!(
        tokens_of(&make, "  # indented"),
        vec![(TokenKind::Comment, "# indented".to_string())]
    );
    assert_eq!(
        tokens_of(&make, "VAR = 1 # inline"),
        vec![
            (TokenKind::Identifier, "VAR".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Comment, "# inline".to_string()),
        ]
    );
    // Escaped `\#` (odd backslash count) is not a comment.
    let escaped = tokens_of(&make, "HASH = \\#");
    assert!(
        escaped.iter().all(|(kind, _)| *kind != TokenKind::Comment),
        "{escaped:?}"
    );
    assert_eq!(
        escaped,
        vec![
            (TokenKind::Identifier, "HASH".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
    // `#` inside a variable reference is part of the identifier.
    assert_eq!(
        tokens_of(&make, "OUT = $(#SYM)"),
        vec![
            (TokenKind::Identifier, "OUT".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(#SYM)".to_string()),
        ]
    );
    // Recipe lines never start comments.
    assert!(tokens_of(&make, "\t# not comment").is_empty());
}

#[test]
fn makefile_targets_and_dependencies() {
    let make = lexer("makefile");
    assert_eq!(
        tokens_of(&make, "all: build test"),
        vec![
            (TokenKind::Target, "all".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "  clean:"),
        vec![
            (TokenKind::Target, "clean".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, ".SUFFIXES:"),
        vec![
            (TokenKind::Target, ".SUFFIXES".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "target:: dep"),
        vec![
            (TokenKind::Target, "target".to_string()),
            (TokenKind::Operator, "::".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "$(TARGET): $(OBJ)"),
        vec![
            (TokenKind::Identifier, "$(TARGET)".to_string()),
            (TokenKind::Operator, ":".to_string()),
            (TokenKind::Identifier, "$(OBJ)".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "$(TARGET) extra: dep"),
        vec![
            (TokenKind::Identifier, "$(TARGET)".to_string()),
            (TokenKind::Target, "extra".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "extra $(TARGET): dep"),
        vec![
            (TokenKind::Target, "extra".to_string()),
            (TokenKind::Identifier, "$(TARGET)".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    // Inline recipe separator is an operator; recipe text stays default.
    let inline = tokens_of(&make, "target: dep ; echo hi");
    assert!(inline.contains(&(TokenKind::Target, "target".to_string())));
    assert!(inline.contains(&(TokenKind::Operator, ";".to_string())));
}

#[test]
fn makefile_variable_assignments_and_references() {
    let make = lexer("makefile");
    for (line, lhs, op) in [
        ("CC = gcc", "CC", "="),
        ("CC := gcc", "CC", ":="),
        ("CFLAGS += -O2", "CFLAGS", "+="),
        ("PREFIX ?= /usr/local", "PREFIX", "?="),
        ("LD=link", "LD", "="),
        ("RULE ::= value", "RULE", "::="),
    ] {
        assert_eq!(
            tokens_of(&make, line),
            vec![
                (TokenKind::Identifier, lhs.to_string()),
                (TokenKind::Operator, op.to_string()),
            ],
            "{line}"
        );
    }
    assert_eq!(
        tokens_of(&make, "OUT = $(CC) ${CFLAGS}"),
        vec![
            (TokenKind::Identifier, "OUT".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(CC)".to_string()),
            (TokenKind::Identifier, "${CFLAGS}".to_string()),
        ]
    );
    // Nested references stay one IDENTIFIER token, as in LexMake.
    assert_eq!(
        tokens_of(&make, "X = $(info $(test))"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(info $(test))".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "X = $(if $(A),(yes),(no))"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(if $(A),(yes),(no))".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "X = $(shell (echo hi))"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(shell (echo hi))".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "X = $(foo ${BAR})"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Identifier, "$(foo ${BAR})".to_string()),
        ]
    );
    // Unclosed references become IDEOL through end of line.
    assert_eq!(
        tokens_of(&make, "X = $("),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Ideol, "$(".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "X = ${FOO"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Ideol, "${FOO".to_string()),
        ]
    );
}

#[test]
fn makefile_recipe_lines_and_prefixes() {
    let make = lexer("makefile");
    // Tab-indented recipes highlight variable references only; `@`, `-`,
    // `+` prefixes and shell text stay default (LexMake bCommand).
    assert_eq!(
        tokens_of(&make, "\t$(CXX) -c $< -o $@"),
        vec![(TokenKind::Identifier, "$(CXX)".to_string())]
    );
    assert!(tokens_of(&make, "\t@echo hi").is_empty());
    assert!(tokens_of(&make, "\t-rm -f out").is_empty());
    assert!(tokens_of(&make, "\t+make all").is_empty());
    assert!(tokens_of(&make, "\tVAR = value").is_empty());
    assert_eq!(
        tokens_of(&make, "\t@echo $(VAR)"),
        vec![(TokenKind::Identifier, "$(VAR)".to_string())]
    );
    // An unclosed reference on a recipe line is IDEOL.
    assert_eq!(
        tokens_of(&make, "\t$(CC"),
        vec![(TokenKind::Ideol, "$(CC".to_string())]
    );
}

#[test]
fn makefile_directives_and_operators() {
    let make = lexer("makefile");
    for line in [
        "include foo.mk",
        "-include gen.mk",
        "ifdef DEBUG",
        "ifndef DEBUG",
        "else",
        "endif",
        "unexport FOO",
        "vpath %.c src",
        "define FOO",
    ] {
        let tokens = tokens_of(&make, line);
        let word = line.split_whitespace().next().unwrap();
        assert!(
            tokens.contains(&(TokenKind::Preprocessor, word.to_string())),
            "{line}: {tokens:?}"
        );
    }
    assert_eq!(
        tokens_of(&make, "ifeq ($(A),x)"),
        vec![
            (TokenKind::Preprocessor, "ifeq".to_string()),
            (TokenKind::Operator, "(".to_string()),
            (TokenKind::Identifier, "$(A)".to_string()),
            (TokenKind::Operator, ",".to_string()),
            (TokenKind::Operator, ")".to_string()),
        ]
    );
    let else_if = tokens_of(&make, "else ifeq ($(A),1)");
    assert!(else_if.contains(&(TokenKind::Preprocessor, "else".to_string())));
    assert!(else_if.contains(&(TokenKind::Preprocessor, "ifeq".to_string())));
    assert!(else_if.contains(&(TokenKind::Operator, ",".to_string())));
    assert!(else_if.contains(&(TokenKind::Operator, ")".to_string())));
    assert_eq!(
        tokens_of(&make, "override CFLAGS += -O2"),
        vec![
            (TokenKind::Preprocessor, "override".to_string()),
            (TokenKind::Identifier, "CFLAGS".to_string()),
            (TokenKind::Operator, "+=".to_string()),
        ]
    );
    // NMAKE `!` directives colour the whole line.
    assert_eq!(
        tokens_of(&make, "!IFDEF DEBUG"),
        vec![(TokenKind::Preprocessor, "!IFDEF DEBUG".to_string())]
    );
    // Directive names are contextual: assignment/target forms stay normal.
    assert_eq!(
        tokens_of(&make, "include = foo"),
        vec![
            (TokenKind::Identifier, "include".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
    assert_eq!(
        tokens_of(&make, "include: foo"),
        vec![
            (TokenKind::Target, "include".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    // Standalone `$` and other delimiters are operators.
    assert_eq!(
        tokens_of(&make, "X = $"),
        vec![
            (TokenKind::Identifier, "X".to_string()),
            (TokenKind::Operator, "=".to_string()),
            (TokenKind::Operator, "$".to_string()),
        ]
    );
}

#[test]
fn makefile_define_block_spans_lines() {
    let make = lexer("makefile");
    let (tokens, state) = make.tokenize_line("define run", LexState::default());
    assert_eq!(tokens, vec![Token::new(0, 6, TokenKind::Preprocessor)]);
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("\t$(CC) -o $@", state);
    assert_eq!(
        token_texts("\t$(CC) -o $@", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("body # not a comment", state);
    assert!(tokens.is_empty());
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("endef", state);
    assert_eq!(tokens, vec![Token::new(0, 5, TokenKind::Preprocessor)]);
    assert!(!state.in_make_define);

    let (tokens, _) = make.tokenize_line("all: dep", state);
    assert_eq!(
        token_texts("all: dep", &tokens),
        vec![
            (TokenKind::Target, "all".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );

    let (tokens, state) = make.tokenize_line("override define foo", LexState::default());
    assert_eq!(
        token_texts("override define foo", &tokens),
        vec![
            (TokenKind::Preprocessor, "override".to_string()),
            (TokenKind::Preprocessor, "define".to_string()),
        ]
    );
    assert!(state.in_make_define);
}

#[test]
fn makefile_recipe_prefix_changes_and_resets() {
    let make = lexer("makefile");
    let (tokens, state) = make.tokenize_line(".RECIPEPREFIX = >", LexState::default());
    assert_eq!(
        token_texts(".RECIPEPREFIX = >", &tokens),
        vec![
            (TokenKind::Identifier, ".RECIPEPREFIX".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
    assert_eq!(state.make_recipe_prefix, Some('>'));

    // The new prefix marks recipe lines; `#` stays recipe text and
    // variable references remain highlighted.
    let (tokens, state) = make.tokenize_line(">echo $(VAR) # not comment", state);
    assert_eq!(
        token_texts(">echo $(VAR) # not comment", &tokens),
        vec![(TokenKind::Identifier, "$(VAR)".to_string())]
    );
    assert_eq!(state.make_recipe_prefix, Some('>'));

    // A tab-prefixed line is no longer a recipe.
    let (tokens, state) = make.tokenize_line("\tVAR = value", state);
    assert_eq!(
        token_texts("\tVAR = value", &tokens),
        vec![
            (TokenKind::Identifier, "VAR".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );

    // `override` and `:=` forms work as well.
    let (_, state) = make.tokenize_line("override .RECIPEPREFIX := ;", state);
    assert_eq!(state.make_recipe_prefix, Some(';'));
    let (tokens, state) = make.tokenize_line(";$(CC)", state);
    assert_eq!(
        token_texts(";$(CC)", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );

    // Empty value resets to the default tab prefix; a comment after the
    // operator is not part of the value.
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = > # comment", state);
    assert_eq!(state.make_recipe_prefix, Some('>'));
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = # comment", state);
    assert_eq!(state.make_recipe_prefix, None);
    let (tokens, state) = make.tokenize_line("\t$(CC) # not comment", state);
    assert_eq!(
        token_texts("\t$(CC) # not comment", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );
    assert_eq!(state.make_recipe_prefix, None);
    // A `;`-prefixed line is parsed as a normal line after the reset.
    let (tokens, _) = make.tokenize_line(";VAR = value", state);
    assert_eq!(
        token_texts(";VAR = value", &tokens),
        vec![
            (TokenKind::Identifier, ";VAR".to_string()),
            (TokenKind::Operator, "=".to_string()),
        ]
    );
}

#[test]
fn makefile_recipe_prefix_variable_expansion_and_undefine() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("TAB = >", LexState::default());
    assert_eq!(
        state.make_variables.get("TAB").map(String::as_str),
        Some(">")
    );
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = $(TAB)", state);
    assert_eq!(state.make_recipe_prefix, Some('>'));
    let (tokens, state) = make.tokenize_line(">echo $(V) # not comment", state);
    assert_eq!(
        token_texts(">echo $(V) # not comment", &tokens),
        vec![(TokenKind::Identifier, "$(V)".to_string())]
    );

    // Braced and recursively defined simple variables expand as well.
    let (_, state) = make.tokenize_line("CH = ${TAB}", state);
    let (_, state) = make.tokenize_line(".RECIPEPREFIX := ${CH}", state);
    assert_eq!(state.make_recipe_prefix, Some('>'));

    // `undefine .RECIPEPREFIX` returns to the default tab prefix.
    let (tokens, state) = make.tokenize_line("undefine .RECIPEPREFIX", state);
    assert_eq!(
        token_texts("undefine .RECIPEPREFIX", &tokens),
        vec![(TokenKind::Preprocessor, "undefine".to_string())]
    );
    assert_eq!(state.make_recipe_prefix, None);
    assert!(!state.make_variables.contains_key(".RECIPEPREFIX"));
    let (tokens, _) = make.tokenize_line("\t$(CC) # recipe", state);
    assert_eq!(
        token_texts("\t$(CC) # recipe", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );

    // Undefining a referenced variable makes its expansion empty.
    let (_, state) = make.tokenize_line("TAB = >", LexState::default());
    let (_, state) = make.tokenize_line("undefine TAB", state);
    assert!(!state.make_variables.contains_key("TAB"));
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = $(TAB)", state);
    assert_eq!(state.make_recipe_prefix, None);

    // A `define` body is tracked for expansion.
    let (_, state) = make.tokenize_line("define RP", LexState::default());
    let (_, state) = make.tokenize_line(";", state);
    let (_, state) = make.tokenize_line("endef", state);
    let (_, state) = make.tokenize_line(".RECIPEPREFIX := $(RP)", state);
    assert_eq!(state.make_recipe_prefix, Some(';'));

    // `override undefine` resets the prefix too.
    let (tokens, state) = make.tokenize_line("override undefine .RECIPEPREFIX", state);
    assert_eq!(
        token_texts("override undefine .RECIPEPREFIX", &tokens),
        vec![
            (TokenKind::Preprocessor, "override".to_string()),
            (TokenKind::Preprocessor, "undefine".to_string()),
        ]
    );
    assert_eq!(state.make_recipe_prefix, None);

    // `define .RECIPEPREFIX` applies its body when `endef` closes it.
    let (_, state) = make.tokenize_line("define .RECIPEPREFIX", state);
    let (_, state) = make.tokenize_line("@", state);
    let (_, state) = make.tokenize_line("endef", state);
    assert_eq!(state.make_recipe_prefix, Some('@'));
}

#[test]
fn makefile_recursive_variable_expansion_is_bounded() {
    let make = lexer("makefile");

    // Self-reference stops instead of recursing until the depth cap.
    let (_, state) = make.tokenize_line("A = $(A)", LexState::default());
    let (_, state) = make.tokenize_line("B := $(A)", state);
    assert_eq!(state.make_variables.get("B").map(String::as_str), Some(""));

    // Mutual reference stops as well.
    let (_, state) = make.tokenize_line("X = $(Y)", LexState::default());
    let (_, state) = make.tokenize_line("Y = $(X)", state);
    let (_, state) = make.tokenize_line("Z := $(X)", state);
    assert_eq!(state.make_variables.get("Z").map(String::as_str), Some(""));

    // A `.RECIPEPREFIX` self-reference through `=` must terminate and
    // leave the default tab prefix.
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = $(.RECIPEPREFIX)b", LexState::default());
    assert_eq!(
        state
            .make_variables
            .get(".RECIPEPREFIX")
            .map(String::as_str),
        Some("$(.RECIPEPREFIX)b")
    );
    assert_eq!(state.make_recipe_prefix, Some('b'));

    // Branching references expand at most MAX_BYTES and MAX_CALLS.
    let (_, mut state) = make.tokenize_line("V0 = x", LexState::default());
    for level in 1..=12 {
        let previous = level - 1;
        let line = format!(
            "V{level} = $(V{previous}) $(V{previous}) $(V{previous}) $(V{previous}) $(V{previous}) $(V{previous}) $(V{previous}) $(V{previous})"
        );
        let (_, next) = make.tokenize_line(&line, state);
        state = next;
    }
    let (_, state) = make.tokenize_line("BIG := $(V12)", state);
    assert!(
        state
            .make_variables
            .get("BIG")
            .is_some_and(|value| value.len() <= MAKE_EXPAND_MAX_BYTES),
        "{:?}",
        state.make_variables.get("BIG").map(String::len)
    );
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = $(V12)", state);
    assert!(state.make_recipe_prefix.is_some());

    // Repeated `:=` references to a wide variable do not hang either.
    let (_, state) = make.tokenize_line("D1 = a a a a a a a a", LexState::default());
    let (_, state) = make.tokenize_line(
        "D2 := $(D1) $(D1) $(D1) $(D1) $(D1) $(D1) $(D1) $(D1)",
        state,
    );
    let wide = "$(D2) ".repeat(64);
    let line = format!("D3 := {wide}");
    let (_, state) = make.tokenize_line(&line, state);
    assert!(
        state
            .make_variables
            .get("D3")
            .is_some_and(|value| value.len() <= MAKE_EXPAND_MAX_BYTES)
    );
}

#[test]
fn makefile_state_clones_share_variable_and_define_storage() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("A = value", LexState::default());
    let (_, state) = make.tokenize_line("define BODY", state);
    let (_, state) = make.tokenize_line("line", state);
    let cloned = state.clone();
    assert!(Arc::ptr_eq(&state.make_variables, &cloned.make_variables));
    assert!(Arc::ptr_eq(
        &state.make_define_stack[0].body,
        &cloned.make_define_stack[0].body
    ));
    // Mutating one clone leaves the other unchanged (copy-on-write).
    let (_, mutated) = make.tokenize_line("more", cloned);
    assert_eq!(state.make_define_stack[0].body.as_str(), "line");
    assert_eq!(mutated.make_define_stack[0].body.as_str(), "line\nmore");
}

#[test]
fn makefile_question_assignment_keeps_existing_and_skips_cow() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("A = first", LexState::default());
    let (_, state) = make.tokenize_line("B ?= created", state);
    assert_eq!(
        state.make_variables.get("A").map(String::as_str),
        Some("first")
    );
    assert_eq!(
        state.make_variables.get("B").map(String::as_str),
        Some("created")
    );

    // Assigning to an existing variable is a no-op and must not trigger
    // copy-on-write on a shared table.
    let cloned = state.clone();
    assert!(Arc::ptr_eq(&state.make_variables, &cloned.make_variables));
    let (_, after) = make.tokenize_line("A ?= ignored", cloned);
    assert_eq!(
        after.make_variables.get("A").map(String::as_str),
        Some("first")
    );
    assert!(
        Arc::ptr_eq(&state.make_variables, &after.make_variables),
        "existing-key ?= must not clone the shared variable table"
    );

    // A new key on a shared table still inserts independently.
    let cloned = state.clone();
    let (_, added) = make.tokenize_line("C ?= new", cloned);
    assert_eq!(
        added.make_variables.get("C").map(String::as_str),
        Some("new")
    );
    assert!(!state.make_variables.contains_key("C"));
}

#[test]
fn makefile_undefine_missing_skips_cow() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("A = first", LexState::default());

    // Undefining a variable that is not defined is a no-op and must not
    // trigger copy-on-write on a shared table.
    let cloned = state.clone();
    assert!(Arc::ptr_eq(&state.make_variables, &cloned.make_variables));
    let (_, after) = make.tokenize_line("undefine MISSING", cloned);
    assert_eq!(
        after.make_variables.get("A").map(String::as_str),
        Some("first")
    );
    assert!(
        Arc::ptr_eq(&state.make_variables, &after.make_variables),
        "missing-key undefine must not clone the shared variable table"
    );

    // Undefining an existing variable still removes it and detaches.
    let cloned = state.clone();
    let (_, removed) = make.tokenize_line("undefine A", cloned);
    assert!(!removed.make_variables.contains_key("A"));
    assert!(!Arc::ptr_eq(&state.make_variables, &removed.make_variables));
    assert_eq!(
        state.make_variables.get("A").map(String::as_str),
        Some("first")
    );
}

#[test]
fn makefile_define_stack_clones_are_independent() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("define outer", LexState::default());
    let cloned = state.clone();
    let (_, nested) = make.tokenize_line("define inner", cloned);
    assert_eq!(state.make_define_stack.len(), 1);
    assert_eq!(state.make_define_stack[0].name, "outer");
    assert_eq!(nested.make_define_stack.len(), 2);
    assert_eq!(nested.make_define_stack[1].name, "inner");
}

#[test]
fn makefile_define_body_continuation_joins_logical_lines() {
    let make = lexer("makefile");
    let (_, state) = make.tokenize_line("define BODY", LexState::default());
    let (tokens, state) = make.tokenize_line("$(A) \\", state);
    assert_eq!(
        token_texts("$(A) \\", &tokens),
        vec![(TokenKind::Identifier, "$(A)".to_string())]
    );
    assert!(state.make_define_continue);
    assert!(state.in_make_define);
    assert_eq!(state.make_define_depth, 1);
    assert!(!state.make_recipe_continue);

    // The physical line after the backslash is still the same logical
    // line, so `endef` there is body text and does not close the block.
    let (tokens, state) = make.tokenize_line("endef", state);
    assert!(tokens.is_empty());
    assert!(state.in_make_define);
    assert_eq!(state.make_define_depth, 1);
    assert!(!state.make_define_continue);

    let (tokens, state) = make.tokenize_line("endef", state);
    assert_eq!(
        token_texts("endef", &tokens),
        vec![(TokenKind::Preprocessor, "endef".to_string())]
    );
    assert!(!state.in_make_define);
    assert_eq!(
        state.make_variables.get("BODY").map(String::as_str),
        Some("$(A) endef")
    );

    // Backslash-newline inside a define body joins with a space and the
    // joined first character can set `.RECIPEPREFIX`.
    let (_, state) = make.tokenize_line("define RP", LexState::default());
    let (_, state) = make.tokenize_line("> \\", state);
    let (_, state) = make.tokenize_line("x", state);
    assert!(!state.make_recipe_continue);
    let (_, state) = make.tokenize_line("endef", state);
    assert_eq!(
        state.make_variables.get("RP").map(String::as_str),
        Some("> x")
    );
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = $(RP)", state);
    assert_eq!(state.make_recipe_prefix, Some('>'));
    let (tokens, _) = make.tokenize_line(">$(CC) # recipe", state);
    assert_eq!(
        token_texts(">$(CC) # recipe", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );
}

#[test]
fn makefile_define_nesting_depth() {
    let make = lexer("makefile");
    let (tokens, state) = make.tokenize_line("define outer", LexState::default());
    assert_eq!(tokens, vec![Token::new(0, 6, TokenKind::Preprocessor)]);
    assert_eq!(state.make_define_depth, 1);
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("override define inner", state);
    assert_eq!(
        token_texts("override define inner", &tokens),
        vec![
            (TokenKind::Preprocessor, "override".to_string()),
            (TokenKind::Preprocessor, "define".to_string()),
        ]
    );
    assert_eq!(state.make_define_depth, 2);
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("$(NAME) body # not a comment", state);
    assert_eq!(
        token_texts("$(NAME) body # not a comment", &tokens),
        vec![(TokenKind::Identifier, "$(NAME)".to_string())]
    );
    assert_eq!(state.make_define_depth, 2);

    let (tokens, state) = make.tokenize_line("endef", state);
    assert_eq!(tokens, vec![Token::new(0, 5, TokenKind::Preprocessor)]);
    assert_eq!(state.make_define_depth, 1);
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("$(INNER)", state);
    assert_eq!(
        token_texts("$(INNER)", &tokens),
        vec![(TokenKind::Identifier, "$(INNER)".to_string())]
    );
    assert!(state.in_make_define);

    let (tokens, state) = make.tokenize_line("endef", state);
    assert_eq!(tokens, vec![Token::new(0, 5, TokenKind::Preprocessor)]);
    assert_eq!(state.make_define_depth, 0);
    assert!(!state.in_make_define);

    let (tokens, _) = make.tokenize_line("all: dep", state);
    assert_eq!(
        token_texts("all: dep", &tokens),
        vec![
            (TokenKind::Target, "all".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
}

#[test]
fn makefile_escaped_hash_parity() {
    let make = lexer("makefile");
    // Odd backslash counts escape `#`, so no comment starts.
    for line in ["HASH = \\#", "HASH = \\\\\\#"] {
        let tokens = tokens_of(&make, line);
        assert_eq!(
            tokens,
            vec![
                (TokenKind::Identifier, "HASH".to_string()),
                (TokenKind::Operator, "=".to_string()),
            ],
            "{line}"
        );
    }
    // Even backslash counts leave `#` unescaped, starting a comment.
    for line in ["HASH = \\\\#", "HASH = \\\\\\\\#"] {
        let tokens = tokens_of(&make, line);
        assert_eq!(
            tokens,
            vec![
                (TokenKind::Identifier, "HASH".to_string()),
                (TokenKind::Operator, "=".to_string()),
                (TokenKind::Comment, "#".to_string()),
            ],
            "{line}"
        );
    }
    // Leading `#` still consumes the whole line.
    assert_eq!(
        tokens_of(&make, "# comment"),
        vec![(TokenKind::Comment, "# comment".to_string())]
    );
}

#[test]
fn makefile_recipe_continuation_lines() {
    let make = lexer("makefile");
    let (tokens, state) = make.tokenize_line("\t$(CC) -o out \\", LexState::default());
    assert_eq!(
        token_texts("\t$(CC) -o out \\", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );
    assert!(state.make_recipe_continue);

    // The next physical line stays recipe text even without a tab:
    // no target, no comment, variable references still highlighted.
    let (tokens, state) = make.tokenize_line("$(CFLAGS) # shell text", state);
    assert_eq!(
        token_texts("$(CFLAGS) # shell text", &tokens),
        vec![(TokenKind::Identifier, "$(CFLAGS)".to_string())]
    );
    assert!(!state.make_recipe_continue);

    // Continuation chains across multiple lines.
    let (_, state) = make.tokenize_line("\t@echo one \\", state);
    assert!(state.make_recipe_continue);
    let (_, state) = make.tokenize_line("two \\", state);
    assert!(state.make_recipe_continue);
    let (tokens, state) = make.tokenize_line("all: dep", state);
    assert!(tokens.is_empty());
    assert!(!state.make_recipe_continue);

    // An even number of trailing backslashes does not continue.
    let (_, state) = make.tokenize_line("\techo two \\\\", LexState::default());
    assert!(!state.make_recipe_continue);
    let (tokens, state) = make.tokenize_line("target: dep", state);
    assert_eq!(
        token_texts("target: dep", &tokens),
        vec![
            (TokenKind::Target, "target".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );

    // Recipe continuation follows a changed `.RECIPEPREFIX`.
    let (_, state) = make.tokenize_line(".RECIPEPREFIX = >", state);
    let (_, state) = make.tokenize_line(">cmd \\", state);
    assert!(state.make_recipe_continue);
    assert_eq!(state.make_recipe_prefix, Some('>'));
    let (tokens, state) = make.tokenize_line("next $(V) # text", state);
    assert_eq!(
        token_texts("next $(V) # text", &tokens),
        vec![(TokenKind::Identifier, "$(V)".to_string())]
    );
    assert!(!state.make_recipe_continue);
}

#[test]
fn makefile_crlf_lines_trim_carriage_return() {
    let make = lexer("makefile");
    let (tokens, _) = make.tokenize_line("target: dep\r", LexState::default());
    assert_eq!(
        token_texts("target: dep\r", &tokens),
        vec![
            (TokenKind::Target, "target".to_string()),
            (TokenKind::Operator, ":".to_string()),
        ]
    );
    let (tokens, _) = make.tokenize_line("# comment\r", LexState::default());
    assert_eq!(
        token_texts("# comment\r", &tokens),
        vec![(TokenKind::Comment, "# comment".to_string())]
    );
    let (tokens, _) = make.tokenize_line("\t$(CC)\r", LexState::default());
    assert_eq!(
        token_texts("\t$(CC)\r", &tokens),
        vec![(TokenKind::Identifier, "$(CC)".to_string())]
    );
    let (_, state) = make.tokenize_line("define block\r", LexState::default());
    assert!(state.in_make_define);
    let (tokens, state) = make.tokenize_line("endef\r", state);
    assert_eq!(
        token_texts("endef\r", &tokens),
        vec![(TokenKind::Preprocessor, "endef".to_string())]
    );
    assert!(!state.in_make_define);
}

#[test]
fn makefile_styles_resolve() {
    let styles = crate::style::StyleTable::embedded();
    let make = styles.lexer("makefile").expect("makefile style table");
    for (kind, name, color) in [
        (TokenKind::Comment, "COMMENT", 0x008000),
        (TokenKind::Preprocessor, "PREPROCESSOR", 0x000080),
        (TokenKind::Identifier, "IDENTIFIER", 0x0000FF),
        (TokenKind::Operator, "OPERATOR", 0x000000),
        (TokenKind::Target, "TARGET", 0xFF0000),
        (TokenKind::Ideol, "IDEOL", 0x000000),
    ] {
        let resolved = make
            .style_for_kind(kind)
            .unwrap_or_else(|| panic!("style for {kind:?}"));
        assert_eq!(resolved.name, name, "{kind:?}");
        assert_eq!(resolved.fg_color, Some(color), "{kind:?}");
    }
}

#[test]
fn make_state_resets_for_embedded_markup() {
    let mut state = LexState {
        in_make_define: true,
        make_define_depth: 2,
        make_recipe_prefix: Some('>'),
        make_recipe_continue: true,
        make_variables: Arc::new(BTreeMap::from([("TAB".to_string(), ">".to_string())])),
        make_define_stack: vec![MakeDefineFrame {
            name: "RP".to_string(),
            body: Arc::new(">".to_string()),
        }],
        make_define_continue: true,
        ..LexState::default()
    };
    let shared = state.clone();
    assert!(Arc::ptr_eq(&state.make_variables, &shared.make_variables));
    state.reset_embedded_code_state();
    assert!(!state.in_make_define);
    assert_eq!(state.make_define_depth, 0);
    assert_eq!(state.make_recipe_prefix, None);
    assert!(!state.make_recipe_continue);
    assert!(state.make_variables.is_empty());
    assert!(state.make_define_stack.is_empty());
    assert!(!state.make_define_continue);
    // Reset must detach from any shared snapshot instead of clearing it.
    assert!(!Arc::ptr_eq(&state.make_variables, &shared.make_variables));
    assert_eq!(
        shared.make_variables.get("TAB").map(String::as_str),
        Some(">")
    );
}

#[test]
fn makefile_lexer_does_not_regress_other_hash_languages() {
    // CMake uses its own lexer, not the Make tokenizer.
    let cmake = lexer("cmake");
    let cmake_tokens = tokens_of(&cmake, "foo: bar");
    assert!(
        cmake_tokens
            .iter()
            .all(|(kind, _)| !matches!(kind, TokenKind::Target | TokenKind::Ideol)),
        "{cmake_tokens:?}"
    );
    let cmake_comment = tokens_of(&cmake, "# cmake comment");
    assert!(
        cmake_comment
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Comment),
        "{cmake_comment:?}"
    );

    // Shell comments still use the generic Hash path.
    let bash = lexer("bash");
    let bash_tokens = tokens_of(&bash, "echo hi # shell");
    assert!(
        bash_tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::CommentLine && text == "# shell"),
        "{bash_tokens:?}"
    );

    // YAML and JSON dedicated lexers remain intact.
    let yaml = lexer("yaml");
    assert!(
        tokens_of(&yaml, "key: value # note")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Comment)
    );
    let json = lexer("json");
    assert!(
        tokens_of(&json, "{\"a\": 1}")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::PropertyName)
    );
    // Perl and Ruby token kinds are untouched.
    assert!(
        tokens_of(&lexer("perl"), "$name = 1")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::PerlScalar)
    );
    assert!(
        tokens_of(&lexer("ruby"), "@name = 1")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::InstanceVar)
    );
}
