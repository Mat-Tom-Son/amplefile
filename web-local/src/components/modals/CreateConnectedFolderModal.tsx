import { TextInputModal } from "./TextInputModal";

export function CreateConnectedFolderModal({ onClose, onCreate }: { onClose: () => void; onCreate: (name: string) => Promise<void> }) {
  return <TextInputModal title="New Connected Folder" label="Name" confirmLabel="Create Folder"
    maxLength={80} onSubmit={onCreate} onClose={onClose} />;
}
