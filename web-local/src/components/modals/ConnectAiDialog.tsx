import { useState } from "react";
import { Check, X } from "../chrome/icons";

import { ModalShell } from "../../ui/ModalShell";
import { ConnectAi, type ConnectedAi } from "../onboarding/ConnectAi";

/** The Connect your AI dialog any surface can open with requestConnectAi(). */
export function ConnectAiDialog({ onClose, onConnected, fixtureMode = false }: {
  onClose: () => void;
  onConnected: () => void;
  fixtureMode?: boolean;
}) {
  const [connected, setConnected] = useState<ConnectedAi | null>(null);
  return (
    <ModalShell labelledBy="connect-ai-title" className="connect-ai-dialog" onClose={onClose}>
        <div className="modal-title">
          <div><h2 id="connect-ai-title">Connect Your AI</h2></div>
          <button className="ui-control ui-control--icon" type="button" onClick={onClose} aria-label="Close"><X size={16} /></button>
        </div>
        {connected ? (
          <div className="connect-ai-dialog-done">
            <p className="onboarding-connected" role="status"><Check size={18} aria-hidden="true" />Default Model set to {connected.modelName} via {connected.appName}.</p>
            <div className="connect-ai-key-actions"><button className="ui-control ui-control--primary" type="button" autoFocus onClick={onClose}>Done</button></div>
          </div>
        ) : (
          <ConnectAi
            fixtureMode={fixtureMode}
            onConnected={(result) => { setConnected(result); onConnected(); }}
          />
        )}
    </ModalShell>
  );
}
