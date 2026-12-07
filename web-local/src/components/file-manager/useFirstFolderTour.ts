import { useEffect, useMemo, useRef, useState } from "react";
import type { ConnectedFolderSummary, TreeEntry } from "../../types";
import { firstFolderName, tourCopy as copy } from "./product-tour-copy";
import { placeNativePath, sameLocation, type FileManagerLocation, type FileManagerPlace } from "./file-manager-places";
import type { TourControls } from "./FileManagerTour";

const documents: FileManagerLocation = { place: { kind: "standard", id: "documents" }, path: "" };

/** Guide the window to the control a step needs. Opening and connecting use the window's own actions. */
export function useFirstFolderTour({ tour, location, folderShown, panelOpen, selection, listing,
  rootOf, connectedFolder, navigate, openInfo, select, make, pick }: {
  tour?: TourControls; location: FileManagerLocation; folderShown: boolean; panelOpen: boolean;
  selection: readonly string[]; listing: { entries: readonly TreeEntry[]; status: string; error: string | null };
  rootOf: (place: FileManagerPlace) => string; connectedFolder: ConnectedFolderSummary | null;
  navigate: (where: FileManagerLocation) => void; openInfo: () => void; select: (paths: string[]) => void;
  make: () => Promise<string>; pick: () => Promise<FileManagerLocation | null>;
}) {
  const step = tour?.step;
  const [wanted, setWanted] = useState<FileManagerLocation>({ ...documents, path: firstFolderName });
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  // Skip followed by Take the Tour can return to the same step during a slow disk operation.
  const visit = useMemo(() => ({ step }), [step]);
  const currentVisit = useRef(visit);
  currentVisit.current = visit;
  const atDocuments = sameLocation(location, documents);
  const storageId = useRef<string | null>(null);
  const nativePath = (where: FileManagerLocation) => placeNativePath(rootOf(where.place), where.path);
  const atWanted = sameLocation(wanted, location) || ((step === "openFolder" || step === "connectFolder") && nativePath(location) === nativePath(wanted));
  const hasItem = step === "openFolder" && listing.entries.some(entry => entry.path === wanted.path && entry.kind === "folder" && !entry.link && !entry.package);

  useEffect(() => {
    if (step === "opening") { storageId.current = null; setFailure(""); setBusy(false); }
    if (step === "storage") {
      storageId.current ??= connectedFolder?.id ?? null;
      if (storageId.current && (!folderShown || location.place.id !== storageId.current || location.path)) {
        navigate({ place: { kind: "connected-folder", id: storageId.current }, path: "" });
      }
      return;
    }
    if (!tour) return;
    if (step === "openFolder" && folderShown && atWanted) { tour.advance("connectFolder"); return; }
    if (step === "connectFolder") {
      if (atWanted && connectedFolder) { tour.advance("storage"); return; }
      if (!folderShown || !atWanted) navigate(wanted);
      if (!panelOpen) openInfo();
      return;
    }
    if (step !== "makeFolder" && step !== "openFolder") return;
    if (!atDocuments || !folderShown) { navigate(documents); return; }
    if (step === "openFolder" && hasItem && (selection.length !== 1 || selection[0] !== wanted.path)) select([wanted.path]);
  }, [step, atDocuments, atWanted, wanted, folderShown, panelOpen, hasItem, selection, location.place.id, location.path, connectedFolder?.id]);

  async function run<T>(operation: () => Promise<T>, success: (result: T) => void, failed: string) {
    setBusy(true);
    setFailure("");
    try {
      const result = await operation();
      if (currentVisit.current === visit) success(result);
    } catch {
      if (currentVisit.current === visit) setFailure(failed);
    } finally {
      if (currentVisit.current === visit) setBusy(false);
    }
  }
  function showConnect(where: FileManagerLocation) {
    setWanted(where);
    setFailure("");
    navigate(where);
    tour?.advance("connectFolder");
  }
  let problem = failure;
  if (atDocuments && listing.error) problem = copy.makeFolder.unavailable;
  else if (step === "connectFolder" && atWanted && listing.error) problem = copy.connectFolder.unavailable;
  else if (step === "openFolder" && atDocuments && listing.status === "ready" && !hasItem) problem = copy.openFolder.missing;
  return {
    busy, problem, ready: atDocuments && folderShown && listing.status === "ready",
    make: () => run(make, path => {
      setWanted({ ...documents, path });
      select([path]);
      tour?.advance("openFolder");
    }, copy.makeFolder.failed),
    connectionFailed: () => { if (currentVisit.current === visit) setFailure(copy.connectFolder.failed); },
    chooseStandard: (id: string) => showConnect({ place: { kind: "standard", id }, path: "" }),
    choose: () => run(pick, where => { if (where) showConnect(where); }, copy.connectFolder.unavailable),
  };
}
