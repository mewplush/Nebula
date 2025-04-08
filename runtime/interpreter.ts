import { NullVal, NumberVal, RuntimeVal, StringVal } from "./values.ts"
import { BinaryExpr, NumericLiteral, Stmt, Program } from "../frontend/ast.ts"

function eval_program(program: Program): RuntimeVal {
    let lastEvaluated: RuntimeVal = { type: "null", value: "null" } as NullVal;
    for (const statement of program.body) {
        lastEvaluated = evaluate(statement);
    } 

    return lastEvaluated;
}

function eval_numeric_binary_expr(lhs: NumberVal | StringVal, rhs: NumberVal | StringVal, operator: string): NumberVal {
    let result: number | string = 0;
    if (lhs.type == "number" && rhs.type == "number") {
        if (operator == "+") {
            result = lhs.value + rhs.value;
        }
        else if (operator == "-") {
            result = lhs.value - rhs.value;
        }
        else if (operator == "/") {
            if (rhs.value == 0) {
                console.error(`Division by zero is not allowed`)
            }
            result = lhs.value / rhs.value;
        }
        else if (operator == "*") {
            result = lhs.value * rhs.value;
        }
        else {
            result = lhs.value % rhs.value;
        }
    } else if (lhs.type == "string" && lhs.type == "string") {
        if (operator == "+") {
            result = lhs.value + rhs.value;
        }
        else {
            console.error(`Cannot execute operation "${operator}" with the values of "${lhs.value} ${operator} ${rhs.value}"`);
        }
    }
    return { value: result as number, type: "number" } as NumberVal;
}

function eval_binary_expr(binop: BinaryExpr): RuntimeVal {
    const lhs = evaluate(binop.left);
    const rhs = evaluate(binop.right);

    if (lhs.type == "number" && rhs.type == "number") {
        return eval_numeric_binary_expr(lhs as NumberVal, rhs as NumberVal, binop.operator);
    } else if (lhs.type == "string" && rhs.type == "string") {
        return eval_numeric_binary_expr(lhs as StringVal, rhs as StringVal, binop.operator);
    }

    return { type: "null", value: "null" } as NullVal;
}
