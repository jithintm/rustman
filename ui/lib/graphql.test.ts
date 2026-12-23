import { buildSchema, introspectionFromSchema, parse, validate } from "graphql";
import { describe, expect, it } from "vitest";
import { operations, readSchema, skeleton } from "./graphql";

const source = buildSchema(`
  enum Size { SMALL LARGE }
  input NewUser { name: String! size: Size! tags: [String!]! nick: String }
  type User { id: ID! name: String friends(first: Int!): [User] home: Address }
  type Address { city: String }
  type Wrapper { user: User address: Address }
  union Any = User | Address
  type Query { user(id: ID!): User users(first: Int, after: String): [User!]! version: String wrapped: Wrapper any: Any }
  type Mutation { addUser(input: NewUser!): User }
`);
const text = JSON.stringify({ data: introspectionFromSchema(source) });

describe("GraphQL from the server", () => {
  const schema = readSchema(text);
  it("lists what can be asked", () => {
    expect(operations(schema, "query")).toEqual(["user", "users", "version", "wrapped", "any"]);
    expect(operations(schema, "subscription")).toEqual([]);
  });
  it("writes queries the server accepts", () => {
    for (const kind of ["query", "mutation"] as const) for (const name of operations(schema, kind)) expect(validate(schema, parse(skeleton(schema, kind, name).query)), name).toEqual([]);
    expect(skeleton(schema, "query", "user")).toEqual({ query: "query User($id: ID!) {\n  user(id: $id) {\n    id\n    name\n  }\n}\n", variables: '{\n  "id": ""\n}\n' });
    expect(JSON.parse(skeleton(schema, "mutation", "addUser").variables)).toEqual({ input: { name: "", size: "SMALL", tags: [""] } });
    expect(JSON.parse(skeleton(schema, "query", "users").variables)).toEqual({ first: null, after: null });
  });
  it("explains why there is nothing", () => {
    const why = (t: string) => { try { readSchema(t); } catch (e) { return e; } };
    expect(why("<html>")).toMatch(/JSON/);
    expect(why('{"errors":[{"message":"introspection is disabled"}]}')).toMatch(/introspection is disabled/);
    expect(why("null")).toMatch(/turned off/);
    expect(why('{"data":{}}')).toMatch(/cannot read/);
  });
});
