/** Apply the host catalog before workspace model discovery and again after a health recheck. */
export function readyChatProviders<T extends { instanceId: string; status: string }>(
  providers: readonly T[], appIds: readonly string[],
): T[] {
  return providers.filter(provider => provider.status === "ready" && appIds.includes(provider.instanceId));
}
