# The native preview has its own install path, desktop identity and profile.
%global debug_package %{nil}
%global __os_install_post %{nil}
Name:           amplefile-native-local
Version:        %{candidate_version}
Release:        %{candidate_revision}.%{candidate_id}
Summary:        AmpleFile Rust Development file manager
URL:            https://amplefile.com
Packager:       Mat-Tom-Son
License:        MIT AND Apache-2.0
Source0:        native-payload.tar
BuildArch:      x86_64
Requires:       vulkan-loader
Requires:       mesa-vulkan-drivers
Requires:       libsecret
Requires:       xdg-utils
Requires:       xdg-desktop-portal
Recommends:     gnome-keyring
Recommends:     tesseract-libs
Recommends:     tesseract-langpack-eng
Recommends:     poppler-utils
Recommends:     udisks2

%description
A native GPUI file manager and Rust Engine for Connected Folder Workers.
The development application uses a separate local profile.

%prep
%build
%install
mkdir -p "%{buildroot}"
tar -xf "%{SOURCE0}" -C "%{buildroot}"

%files
/opt/amplefile-native-local
%{_bindir}/amplefile-native
%{_datadir}/applications/com.amplefile.desktop.rust-development.desktop
%{_datadir}/icons/hicolor/*/apps/com.amplefile.desktop.rust-development.*
%license %{_licensedir}/amplefile-native-local/LICENSE
