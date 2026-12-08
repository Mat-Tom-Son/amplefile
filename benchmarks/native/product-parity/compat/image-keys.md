# Released image-provider keys

Migration applies to a separately named copy of a released profile. To test
migration, use a disposable copy as the preview state directory and set
`AMPLEFILE_IMPORT_RELEASED_IMAGE_KEYS` to that copy's absolute path for the
Engine launch. Both default profile names are excluded. The preview reads the
legacy wallet entry only after finding an eligible ciphertext in that copy.
It stores new keys under its own keyring service and profile-specific account.
Deleting a preview credential leaves the wallet entry and copied ciphertext
intact.

The private fixture uses Electron 43.9.1's name and safe-storage layout from
Linux 0.4.1. The pinned Chromium v11 provider derives a 128-bit key with
PBKDF2-HMAC-SHA1, the salt `saltysalt`, and one iteration. The fixture uses
Python and OpenSSL to write `v11` followed by AES-128-CBC ciphertext with
PKCS#7 padding and sixteen spaces for the IV. The fixture's keyring password
is the base64 text of sixteen synthetic bytes. Secret Service uses the
`application=AmpleFile` attribute and Chromium schema. Electron's async
KWallet writer uses the `AmpleFile Keys` folder and `AmpleFile Safe Storage`
entry. [Electron's provider configuration](https://raw.githubusercontent.com/electron/electron/v43.9.1/shell/browser/browser_process_impl.cc#L439)
[Chromium's v11 provider](https://raw.githubusercontent.com/chromium/chromium/150.0.7871.250/components/os_crypt/async/browser/freedesktop_secret_key_provider.cc)
[Chromium's encryptor](https://raw.githubusercontent.com/chromium/chromium/150.0.7871.250/components/os_crypt/async/common/encryptor.cc)

Run either of the commands below with the Engine unit test executable and a
short temporary directory. Each starts a disposable D-Bus session, Xvfb,
and an unlocked GNOME keyring. The KWallet variant additionally starts the
real KDE KWallet 6 daemon using the disposable Secret Service as its backing
store and makes the fixture entry through the KWallet D-Bus API. It confirms
the Secret Service lookup by application cannot find the wallet entry.

```sh
bash benchmarks/native/engine/qualify-image-keyring.sh --v11-fixture ENGINE_TEST_BINARY
bash benchmarks/native/engine/qualify-image-keyring.sh --kwallet6-fixture ENGINE_TEST_BINARY
```

Both checks passed. They restored from a backup after encountering a damaged
primary, passed the recovered key through the image request's authentication
header to a loopback server, received a PNG, and verified preview removal. The
released ciphertext survived migration. The KWallet fixture refused an
unexpected bus socket and a HOME outside the test directory before connecting.
The regular Engine suite restored a known key through each of the three
KWallet D-Bus endpoints, then removed the fixture wallet service and checked
that the same Engine session could still use its recovered key. KDE 4 and a
standalone KDE 5 daemon were unavailable for live tests. The tests did not
launch an installed AmpleFile or call an image provider.

The reviewed RPM and DEB both declare libsecret and recommend GNOME
Keyring. The package verifier checked these relationships against the
built package metadata. The extracted DEB command ran in Ubuntu 24.04.
[Platform5 package verification](../platform5/review-packages.json)
