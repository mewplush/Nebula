export type ValueType = "null"
    | "number"
    | "string";

export interface RuntimeVal {
    type: ValueType;
};

export interface NullVal extends RuntimeVal {
    type: "null";
    value: "null";
}

export interface NumberVal extends RuntimeVal {
    type: "number";
    value: number;
}

export interface StringVal extends RuntimeVal {
    type: "string";
    value: string;
}
