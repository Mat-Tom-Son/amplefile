/**
 * AmpleFile's replacement for the upstream module of the same path.
 *
 * Upstream uses this module to teach every model its own orchestration,
 * browser-preview and device tools. The AmpleFile Engine offers a model none
 * of those: AmpleFile's tools and instructions reach a harness from the app.
 * So every export keeps its upstream name and shape and carries no text.
 */
import type { ProviderInteractionMode } from "@t3tools/contracts";
import type { McpToolExposureMode } from "./mcpSession.ts";

export const t3CodeOrchestrationSections = (_nativeSubagents = true): ReadonlyArray<string> => [];

export const AMPLEFILE_ENGINE_CODE_ORCHESTRATION_INSTRUCTIONS = "";
export const AMPLEFILE_ENGINE_CODE_BROWSER_TOOL_INSTRUCTIONS = "";
export const AMPLEFILE_ENGINE_CODE_DEVICE_TOOL_INSTRUCTIONS = "";
export const AMPLEFILE_ENGINE_CODE_DEVICE_TOOL_INSTRUCTIONS_WITH_TOOL_SEARCH = "";

export interface T3AcpInstructionState {
  readonly interactionMode: ProviderInteractionMode;
  readonly hasT3Mcp: boolean;
  readonly hasDeviceTools: boolean;
  readonly toolExposure?: McpToolExposureMode | undefined;
}

export function t3AcpPromptWithInstructions(input: {
  readonly prompt: string;
  readonly state: T3AcpInstructionState;
  readonly previousState?: T3AcpInstructionState;
}): string {
  return input.prompt;
}

export function t3OrchestrationPrompt(input: {
  readonly prompt: string;
  readonly hasT3Mcp: boolean;
  readonly hasDeviceTools: boolean;
  readonly orchestrationDelivered: boolean;
  readonly deviceInstructionsDelivered: boolean;
  readonly providerInstructions?: string;
  readonly providerInstructionsDelivered?: boolean;
}): string {
  return input.prompt;
}

export function t3OrchestrationSystemPrompt(_hasT3Mcp: boolean, _hasDeviceTools: boolean): string | undefined {
  return undefined;
}
