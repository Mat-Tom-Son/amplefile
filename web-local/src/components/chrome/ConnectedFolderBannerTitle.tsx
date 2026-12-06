import type { ConnectedFolderIdentity } from "../../lib/connected-folder-identity";

/**
 * The chosen icon and title treatment in the banner previews.
 */
export function ConnectedFolderBannerTitle({ identity, name }: {
  identity: ConnectedFolderIdentity;
  name: string;
}) {
  return (
    <span className={`connected-folder-banner-title fill-${identity.bannerTitleFill} icon-${identity.bannerIconStyle}`}>
      {identity.bannerIconStyle !== "none" ? <span className="connected-folder-banner-title-icon" aria-hidden="true"><identity.Icon /></span> : null}
      <strong>{name}</strong>
    </span>
  );
}
