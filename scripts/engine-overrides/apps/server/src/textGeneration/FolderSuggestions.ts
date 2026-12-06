import { TextGenerationError, type ModelSelection } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import { ProviderInstallationGate } from "../provider/ProviderInstallationGate.ts";
import { ProviderInstanceRegistry } from "../provider/ProviderInstanceRegistry.ts";

/** A single structured reply from the selected harness, outside any project or thread. */
export const makeFolderSuggestions = Effect.gen(function* () {
  const registry = yield* ProviderInstanceRegistry;
  const gate = yield* ProviderInstallationGate;
  const fs = yield* FileSystem.FileSystem;
  return (input: { prompt: string; modelSelection: ModelSelection }) => gate.execute(
    input.modelSelection.instanceId,
    Effect.gen(function* () {
      const instance = yield* registry.getInstance(input.modelSelection.instanceId);
      const generate = instance?.textGeneration.generateFolderSuggestions;
      if (!generate) return yield* new TextGenerationError({
        operation: "generateFolderSuggestions", detail: "This model cannot write suggestions.",
      });
      const cwd = yield* fs.makeTempDirectoryScoped({ prefix: "amplefile-suggestions-" }).pipe(
        Effect.mapError(() => new TextGenerationError({
          operation: "generateFolderSuggestions", detail: "Could not open a temporary folder.",
        })),
      );
      return yield* generate({ ...input, cwd });
    }).pipe(Effect.scoped),
  );
});
