use oxc::ast::ast::{
    ArrowFunctionExpression, AwaitExpression, ForOfStatement, Function, VariableDeclaration,
    VariableDeclarationKind,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::ScopeFlags;

use crate::script::{ScriptSyntax, with_program};
use crate::source::line_of;

#[derive(Default)]
struct TopLevelWaits {
    function_depth: usize,
    found: Vec<usize>,
}

impl TopLevelWaits {
    fn note(&mut self, offset: u32) {
        if self.function_depth == 0 {
            self.found.push(offset as usize);
        }
    }
}

impl<'a> Visit<'a> for TopLevelWaits {
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.function_depth += 1;
        walk::walk_function(self, function, flags);
        self.function_depth -= 1;
    }

    fn visit_arrow_function_expression(&mut self, function: &ArrowFunctionExpression<'a>) {
        self.function_depth += 1;
        walk::walk_arrow_function_expression(self, function);
        self.function_depth -= 1;
    }

    fn visit_await_expression(&mut self, expression: &AwaitExpression<'a>) {
        self.note(expression.span.start);
        walk::walk_await_expression(self, expression);
    }

    fn visit_for_of_statement(&mut self, statement: &ForOfStatement<'a>) {
        if statement.r#await {
            self.note(statement.span.start);
        }
        walk::walk_for_of_statement(self, statement);
    }

    fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
        if declaration.kind == VariableDeclarationKind::AwaitUsing {
            self.note(declaration.span.start);
        }
        walk::walk_variable_declaration(self, declaration);
    }
}

pub fn wait_lines(path: &str, content: &str) -> Result<Vec<usize>, ScriptSyntax> {
    let offsets = with_program(path, content, |program| {
        let mut waits = TopLevelWaits::default();
        waits.visit_program(program);
        waits.found
    })?;
    Ok(offsets.into_iter().map(|offset| line_of(content, offset)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(content: &str) -> Vec<usize> {
        wait_lines("host/a.ts", content).unwrap()
    }

    #[test]
    fn finds_a_wait_that_runs_while_the_module_loads() {
        let source = "const a = 1;\nconst MODULE = await load();\nfor await (const b of c) {}\n";
        assert_eq!(waits(source), vec![2, 3]);
    }

    #[test]
    fn finds_a_resource_declared_with_await_using() {
        assert_eq!(waits("const a = 1;\nawait using b = open();\n"), vec![2]);
        assert_eq!(waits("async function c() {\n\tawait using d = open();\n}\n"), Vec::<usize>::new());
    }

    #[test]
    fn accepts_waits_inside_functions_and_methods() {
        let source = concat!(
            "export async function a() { await b(); }\n",
            "const c = async () => await d();\n",
            "export class E { async f() { for await (const g of h) {} } }\n",
        );
        assert_eq!(waits(source), Vec::<usize>::new());
    }
}
