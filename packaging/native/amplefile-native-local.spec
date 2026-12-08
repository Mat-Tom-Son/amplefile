# The native preview has its own install path, desktop identity and profile.
%global debug_package %{nil}
%global __os_install_post %{nil}
Name:           %{preview_package}
Version:        %{candidate_version}
Release:        %{candidate_revision}.%{candidate_id}
Summary:        %{preview_profile} file manager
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
/opt/%{preview_package}
%{_bindir}/%{preview_command}
%{_datadir}/applications/%{preview_app_id}.desktop
%{_datadir}/icons/hicolor/*/apps/%{preview_app_id}.*
%license %{_licensedir}/%{preview_package}/LICENSE
