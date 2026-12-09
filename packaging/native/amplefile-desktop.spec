# Linux package continuation from 0.4.1.
%global debug_package %{nil}
%global __os_install_post %{nil}
Name:           %{application_package}
Version:        %{candidate_version}
Release:        %{candidate_revision}
Summary:        %{application_profile} file manager
URL:            https://amplefile.com
Packager:       Mat-Tom-Son
# Project, model, Node.js, and the bundled npm distribution. See payload notices.
License:        MIT AND Apache-2.0 AND Artistic-2.0 AND BSD-2-Clause AND BSD-3-Clause AND BlueOak-1.0.0 AND CC-BY-3.0 AND CC-BY-SA-4.0 AND CC0-1.0 AND ISC AND MPL-2.0 AND Unicode-3.0 AND Zlib
Source0:        native-payload.tar
BuildArch:      x86_64
Obsoletes:      %{development_package}
Conflicts:      %{development_package}
Requires:       vulkan-loader
Requires:       mesa-vulkan-drivers
Requires:       libsecret
Requires:       xdg-utils
Requires:       xdg-desktop-portal
Recommends:     gnome-keyring
Recommends:     udisks2

%description
A native GPUI file manager and Rust Engine for Connected Folder Workers.


%prep
%build
%install
mkdir -p "%{buildroot}"
tar -xf "%{SOURCE0}" -C "%{buildroot}"

%pre
@CHECK_CLI_LINK@

%postun
if [ "${1:-0}" -ge 1 ]; then
@RESTORE_CLI_LINK@
fi

%files
%{application_prefix}
%{application_cli_path}
%{application_desktop_path}
%{_datadir}/applications/%{application_desktop_entry}
%{_datadir}/icons/hicolor/*/apps/%{application_icon}.*
%{_datadir}/dbus-1/services/%{application_picker_bus}.service
%{_datadir}/xdg-desktop-portal/portals/%{application_command}.portal
%config(noreplace) %{application_repo_path}
%{application_key_path}
%license %{_licensedir}/%{application_package}/LICENSE
