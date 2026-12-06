import type { ComponentProps } from "react";
import { Wand2, Braces } from "lucide-react";
import { useT } from "../../i18n";
import type { WorkspaceState } from "../../store/workspace";
import type {
  BinaryBody,
  BodySpec,
  FormDataBody,
  GraphQLBody,
} from "../../types";
import { BinaryEditor } from "../BinaryEditor";
import { FormDataEditor } from "../FormDataEditor";
import { KeyValueTable } from "../KeyValueTable";
import { VariableInput } from "../VariableInput";
import { Badge } from "../ui";
import { BODY_TYPES, LABEL_CLASS } from "./shared";

type Translate = ReturnType<typeof useT>;
type Suggestions = ComponentProps<typeof VariableInput>["suggestions"];
type IntrospectionSchema = WorkspaceState["introspectionSchema"];

export interface BodyEditorProps {
  t: Translate;
  body: BodySpec;
  setBody: (next: BodySpec) => void;
  suggestions: Suggestions;
  jsonError: string | null;
  formatJson: () => void;
  introspecting: boolean;
  introspectionSchema: IntrospectionSchema;
  introspectionError: string | null;
  introspect: () => void;
  clearIntrospection: () => void;
  onBulkEdit: (target: "formUrlEncoded" | "formData") => void;
  inputClass: string;
}

export function BodyEditor({
  t,
  body,
  setBody,
  suggestions,
  jsonError,
  formatJson,
  introspecting,
  introspectionSchema,
  introspectionError,
  introspect,
  clearIntrospection,
  onBulkEdit,
  inputClass,
}: BodyEditorProps) {
  const fillHeight = body.type === "json" || body.type === "raw";

  return (
    <div className={fillHeight ? "flex min-h-0 flex-1 flex-col gap-3" : "space-y-3"}>
      <div className="wb-segment shrink-0 self-start">
        {BODY_TYPES.map((option) => (
          <button
            key={option.value}
            type="button"
            className={body.type === option.value ? "active" : ""}
            onClick={() => {
              if (option.value === "json") setBody({ type: "json", content: "" });
              else if (option.value === "raw")
                setBody({ type: "raw", content: "", contentType: "text/plain" });
              else if (option.value === "formUrlEncoded")
                setBody({ type: "formUrlEncoded", items: [] });
              else if (option.value === "formData")
                setBody({ type: "formData", items: [] });
              else if (option.value === "binary")
                setBody({ type: "binary", data: "", fileName: "", contentType: "" });
              else if (option.value === "graphql")
                setBody({ type: "graphql", query: "", variables: "" });
              else setBody({ type: "none" });
            }}
          >
            {option.label}
          </button>
        ))}
      </div>

      {body.type === "none" && (
        <p className="wb-hint !py-8 text-center">{t("request.editor.body.none")}</p>
      )}

      {(body.type === "json" || body.type === "raw") && (
        <>
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <span className="font-mono text-2xs text-ink-faint">
              {body.type === "json"
                ? "application/json; charset=utf-8"
                : body.contentType || "text/plain"}
            </span>
            {body.type === "json" && (
              <button
                type="button"
                className="wb-chip !h-6 !px-2 !text-[10px]"
                disabled={jsonError !== null || !body.content.trim()}
                onClick={formatJson}
              >
                <Wand2 className="h-3 w-3" />
                {t("request.editor.body.formatJson")}
              </button>
            )}
            {jsonError && (
              <Badge tone="warning">
                <Braces className="mr-1 h-3 w-3" />
                {t("request.editor.body.jsonHint")}
              </Badge>
            )}
          </div>
          {body.type === "raw" && (
            <div className="max-w-sm shrink-0">
              <label className={LABEL_CLASS}>Content-Type</label>
              <VariableInput
                className={`${inputClass} font-mono`}
                value={body.contentType}
                suggestions={suggestions}
                ariaLabel="Content-Type"
                onChange={(contentType) =>
                  setBody({ type: "raw", content: body.content, contentType })
                }
              />
            </div>
          )}
          <div className="wb-script-main wb-body-editor min-h-[220px] flex-1">
            <VariableInput
              multiline
              className="wb-code scrollbar-thin"
              value={body.content}
              suggestions={suggestions}
              spellCheck={false}
              placeholder={body.type === "json" ? '{\n  "key": "value"\n}' : t("request.editor.body.rawPlaceholder")}
              ariaLabel={t("request.editor.body.aria")}
              onChange={(content) =>
                body.type === "json"
                  ? setBody({ type: "json", content })
                  : setBody({ type: "raw", content, contentType: body.contentType })
              }
            />
          </div>
          {jsonError && <p className="shrink-0 text-2xs text-amber-700">{jsonError}</p>}
        </>
      )}

      {body.type === "formUrlEncoded" && (
        <KeyValueTable
          items={body.items}
          onChange={(items) => setBody({ type: "formUrlEncoded", items })}
          keyPlaceholder="request.editor.body.form.keyPlaceholder"
          valuePlaceholder="request.editor.body.form.valuePlaceholder"
          suggestions={suggestions}
          onBulkEdit={() => onBulkEdit("formUrlEncoded")}
        />
      )}

      {body.type === "formData" && (
        <FormDataEditor
          items={(body as FormDataBody).items}
          onChange={(items) => setBody({ type: "formData", items })}
          suggestions={suggestions}
          onBulkEdit={() => onBulkEdit("formData")}
        />
      )}

      {body.type === "binary" && (
        <BinaryEditor
          body={body as BinaryBody}
          onChange={(next) => setBody(next)}
        />
      )}

      {body.type === "graphql" && (
        <div className="space-y-3">
          <div>
            <div className="flex items-center justify-between">
              <label className={LABEL_CLASS}>Query</label>
              <button
                type="button"
                className="wb-chip !h-6 !px-2 !text-[10px]"
                title={t("request.editor.graphql.introspect.title")}
                disabled={introspecting}
                onClick={() => (introspectionSchema ? clearIntrospection() : void introspect())}
              >
                <Wand2 className="h-3 w-3" />
                {introspecting
                  ? t("request.editor.graphql.introspecting")
                  : introspectionSchema
                    ? t("request.editor.graphql.collapse")
                    : t("request.editor.graphql.fetch")}
              </button>
            </div>
            <div className="wb-script-main !h-44">
              <VariableInput
                multiline
                className="wb-code scrollbar-thin"
                value={(body as GraphQLBody).query}
                suggestions={suggestions}
                spellCheck={false}
                placeholder={"query {\n  user(id: 1) {\n    name\n  }\n}"}
                ariaLabel={t("request.editor.graphql.query.aria")}
                onChange={(query) =>
                  setBody({
                    type: "graphql",
                    query,
                    variables: (body as GraphQLBody).variables,
                  })
                }
              />
            </div>
          </div>
          {introspectionError && (
            <p className="text-xs text-red-500">{introspectionError}</p>
          )}
          {introspectionSchema && (
            <div className="max-h-60 overflow-y-auto rounded-md border border-surface-border bg-surface p-2.5">
              <p className="mb-1.5 text-2xs text-ink-faint">
                Schema 大纲 · Query: <span className="font-mono">{introspectionSchema.queryType}</span>
                {introspectionSchema.mutationType && (
                  <>
                    {" · "}
                    Mutation: <span className="font-mono">{introspectionSchema.mutationType}</span>
                  </>
                )}
              </p>
              {introspectionSchema.types.map((type) => (
                <div key={type.name} className="mb-2">
                  <div className="font-mono text-xs font-semibold text-ink">
                    {type.name}
                    <span className="ml-1.5 text-2xs font-normal text-ink-faint">{type.kind}</span>
                  </div>
                  <div className="ml-3 border-l border-surface-border pl-2.5">
                    {type.fields.map((field) => (
                      <div key={field.name} className="font-mono text-2xs text-ink-soft">
                        {field.name}
                        {field.args.length > 0 && (
                          <span className="text-ink-faint">
                            ({field.args.map((arg) => `${arg.name}: ${arg.type}`).join(", ")})
                          </span>
                        )}
                        <span className="text-brand-600">: {field.type}</span>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          )}
          <div>
            <label className={LABEL_CLASS}>{t("request.editor.graphql.variables.label")}</label>
            <div className="wb-script-main !h-28">
              <VariableInput
                multiline
                className="wb-code scrollbar-thin"
                value={(body as GraphQLBody).variables}
                suggestions={suggestions}
                spellCheck={false}
                placeholder={'{\n  "id": 1\n}'}
                ariaLabel={t("request.editor.graphql.variables.aria")}
                onChange={(variables) =>
                  setBody({
                    type: "graphql",
                    query: (body as GraphQLBody).query,
                    variables,
                  })
                }
              />
            </div>
          </div>
          <p className="wb-hint">
            {t("request.editor.graphql.hint.1")}{" "}
            <code className="font-mono">application/json</code>{" "}
            {t("request.editor.graphql.hint.2")}{" "}
            <code className="font-mono">{"{ query, variables }"}</code>
            {t("request.editor.graphql.hint.3")}
            <code className="font-mono">{"{{VAR}}"}</code>{" "}
            {t("request.editor.graphql.hint.4")}
          </p>
        </div>
      )}
    </div>
  );
}
