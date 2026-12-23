import { buildClientSchema, getIntrospectionQuery, getNamedType, isEnumType, isInputObjectType, isLeafType, isListType, isNonNullType, isObjectType, isInterfaceType, isRequiredArgument, isRequiredInputField, type GraphQLField, type GraphQLInputType, type GraphQLOutputType, type GraphQLSchema } from "graphql";

export const INTROSPECTION = getIntrospectionQuery({ descriptions: true });

/** Reads the answer to INTROSPECTION. Throws a sentence that can be shown. */
export function readSchema(text: string): GraphQLSchema {
  let answer: { data?: unknown; errors?: { message?: string }[] };
  try { answer = JSON.parse(text); } catch { throw "The server did not answer with JSON. Check the address."; }
  if (!answer?.data) throw answer?.errors?.[0]?.message ? `The server does not share its fields: ${answer.errors[0].message}` : "The server did not describe its fields. It may have this turned off.";
  try { return buildClientSchema(answer.data as Parameters<typeof buildClientSchema>[0]); } catch { throw "The server described its fields in a way Yonder cannot read."; }
}

export type Kind = "query" | "mutation" | "subscription";
const root = (schema: GraphQLSchema, kind: Kind) => (kind === "query" ? schema.getQueryType() : kind === "mutation" ? schema.getMutationType() : schema.getSubscriptionType());
export const operations = (schema: GraphQLSchema, kind: Kind) => Object.keys(root(schema, kind)?.getFields() ?? {});

function example(type: GraphQLInputType, depth = 0): unknown {
  if (isNonNullType(type)) return example(type.ofType, depth);
  if (isListType(type)) return depth > 3 ? [] : [example(type.ofType, depth + 1)];
  if (isEnumType(type)) return type.getValues()[0]?.name ?? "";
  if (isInputObjectType(type)) return depth > 3 ? {} : Object.fromEntries(Object.values(type.getFields()).filter(isRequiredInputField).map((x) => [x.name, example(x.type, depth + 1)]));
  return { Int: 0, Float: 0, Boolean: false }[type.name] ?? "";
}
/** The plain fields of a type. One level of objects, when there is nothing plain to ask for. */
function fields(type: GraphQLOutputType, indent: string, depth = 0): string {
  const named = getNamedType(type);
  if (isLeafType(named)) return "";
  const open = isObjectType(named) || isInterfaceType(named) ? Object.values(named.getFields()).filter((x) => !x.args.some(isRequiredArgument)) : [];
  const plain = open.filter((x) => isLeafType(getNamedType(x.type))).map((x) => x.name);
  const nested = plain.length || depth > 1 ? [] : open.slice(0, 3).map((x) => x.name + fields(x.type, `${indent}  `, depth + 1));
  const all = plain.length ? plain : nested.length ? nested : ["__typename"];
  return ` {\n${all.map((x) => `${indent}  ${x}\n`).join("")}${indent}}`;
}
/** A query that can be sent once its values are filled in. */
export function skeleton(schema: GraphQLSchema, kind: Kind, name: string): { query: string; variables: string } {
  const field: GraphQLField<unknown, unknown> | undefined = root(schema, kind)?.getFields()[name];
  if (!field) return { query: "", variables: "" };
  const needed = field.args.filter(isRequiredArgument), args = needed.length ? needed : field.args.filter((a) => isLeafType(getNamedType(a.type))).slice(0, 3);
  const heading = args.length ? `(${args.map((a) => `$${a.name}: ${a.type}`).join(", ")})` : "", passed = args.length ? `(${args.map((a) => `${a.name}: $${a.name}`).join(", ")})` : "";
  return {
    query: `${kind} ${name[0].toUpperCase()}${name.slice(1)}${heading} {\n  ${name}${passed}${fields(field.type, "  ")}\n}\n`,
    // Optional ones stay null, which a server takes as "not given".
    variables: args.length ? `${JSON.stringify(Object.fromEntries(args.map((a) => [a.name, isRequiredArgument(a) ? example(a.type) : null])), null, 2)}\n` : "",
  };
}
