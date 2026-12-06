import type { ModelChoice, ModelDefaults, ModelDefaultsTarget } from "../../../src/shared/model-defaults";
import { api } from "./api";

export function saveModelChoice(target: ModelDefaultsTarget, choice: ModelChoice | null) {
  return api<ModelDefaults>("/api/agent/model-defaults", { method: "PUT", body: { target, choice } });
}
