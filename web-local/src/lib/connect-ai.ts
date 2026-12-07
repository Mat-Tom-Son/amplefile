/**
 * Any surface can ask for the Connect your AI dialog: the
 * composer's Connect AI chip, a turn that stopped for lack of a model, or Set
 * up for me before any AI is connected. The app shell owns the one dialog and
 * registers here. The caller learns whether the default model was saved.
 */
let openDialog: ((complete: (connected: boolean) => void) => void) | undefined;

export function requestConnectAi(): Promise<boolean> {
  return new Promise((complete) => {
    if (openDialog) openDialog(complete);
    else complete(false);
  });
}

export function onConnectAiRequested(listener: NonNullable<typeof openDialog>): () => void {
  openDialog = listener;
  return () => { if (openDialog === listener) openDialog = undefined; };
}
