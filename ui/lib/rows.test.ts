import { expect, it } from "vitest";
import { readRows } from "./rows";

it("reads the rows of a CSV file as variables", () => {
  expect(readRows("u.csv", [["id ", "", "name"], ["1", "x", "Ann"], ["2"]])).toEqual({ file: "u.csv", names: ["id", "name"], rows: [{ id: "1", name: "Ann" }, { id: "2" }] });
});
