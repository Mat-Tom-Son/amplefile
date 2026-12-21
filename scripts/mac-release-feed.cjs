// The one GitHub repository AmpleFile's Mac releases live in: the source
// repository. The packaged app checks its GitHub Releases for updates, the
// publisher publishes there and nowhere else, and download links point there.
// It is decided here, once, for the builder configuration (CommonJS), the
// build, release, and publish scripts, the verifiers, and the website.

function macReleaseRepository(identity) {
  const source = repository(identity.sourceRepositoryOwner, identity.sourceRepositoryName);
  // The bridge has finished. A missing or obsolete stage must never send a
  // build or its publisher back to the retired repository.
  if (identity.macUpdateFeedStage !== "source-repository" || sameRepository(source, legacyMacBridge.repository)) {
    throw new Error("The Mac update feed stage must name the current source repository.");
  }
  return source;
}

function repository(owner, repo) {
  const value = { owner: text(owner), repo: text(repo) };
  if (!/^[A-Za-z0-9][A-Za-z0-9-]*$/.test(value.owner) || !/^[A-Za-z0-9._-]+$/.test(value.repo)) {
    throw new Error(`Invalid GitHub repository ${JSON.stringify(`${value.owner}/${value.repo}`)}.`);
  }
  return Object.freeze({ ...value, slug: `${value.owner}/${value.repo}` });
}

function sameRepository(left, right) {
  return Boolean(left && right)
    && text(left.owner).toLowerCase() === text(right.owner).toLowerCase()
    && text(left.repo).toLowerCase() === text(right.repo).toLowerCase();
}

function text(value) {
  return typeof value === "string" ? value.trim() : "";
}

// Copies through 0.1.4 read this fixed feed. Its last release points them to the source repository.
const legacyMacBridge = Object.freeze({ repository: repository("Mat-Tom-Son", "amplefile-mac-releases"), tag: "v0.1.5" });

module.exports = { macReleaseRepository, sameRepository, legacyMacBridge };
