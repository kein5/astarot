import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule } from "../../../../../../../logics/test/hookHarness.ts";

// What is wrong with a field's value, in words under the field (#1111). The field names it by its id
// in aria-describedby, and the words are announced when they appear.
test("the problem is announced and carries the id its field points to", async () => {
    const { FieldProblem } = await loadModule<typeof import("./FieldProblem.tsx")>(new URL("./FieldProblem.tsx", import.meta.url), hooks());
    const problem = FieldProblem({ id: "deepl_auth_key_problem", text: "Enter a key of 36 or more characters." });
    assert.equal(problem.type, "p");
    assert.deepEqual([problem.props.id, problem.props.role, problem.props.children],
        ["deepl_auth_key_problem", "alert", "Enter a key of 36 or more characters."]);
});
