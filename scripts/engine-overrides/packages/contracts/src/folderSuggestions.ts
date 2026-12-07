import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import * as Rpc from "effect/rpc/Rpc";
import { EnvironmentAuthorizationError } from "./auth.ts";
import { TextGenerationError } from "./git.ts";
import { ModelSelection } from "./modelSelection.ts";

// Keep usable siblings when a text-only provider returns a malformed entry.
// The host drops empty strings and applies the catalog and display limits.
const shortText = Schema.String.check(Schema.isMaxLength(128)).pipe(
  Schema.catchDecoding(() => Effect.succeedSome("")),
);
const shortList = Schema.Array(shortText).check(Schema.isMaxLength(8));
export const FolderSuggestionsOutput = Schema.Struct({ suggestions: shortList, templateIds: shortList });

export const FolderSuggestionsRpc = Rpc.make("server.generateFolderSuggestions", {
  payload: { prompt: Schema.String.check(Schema.isMaxLength(16_384)), modelSelection: ModelSelection },
  success: FolderSuggestionsOutput,
  error: Schema.Union([TextGenerationError, EnvironmentAuthorizationError]),
});
