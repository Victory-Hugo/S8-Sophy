#!/usr/bin/env bash
# Source in the repository root only. Stock distro dependencies need no prefix.
# The optional local prefix holds extracted headers, development symlinks and
# test utilities for machines with the GTK/WebKit runtime but no system headers.
if [[ -d "$PWD/.local/desktop/usr" ]]; then
  _sophy_prefix=$PWD/.local/desktop/usr
  _sophy_arch=$(dpkg-architecture -qDEB_HOST_MULTIARCH)
  _sophy_lib=$_sophy_prefix/lib/$_sophy_arch
  export PKG_CONFIG_PATH="$_sophy_lib/pkgconfig:$_sophy_prefix/share/pkgconfig:/usr/lib/$_sophy_arch/pkgconfig:/usr/share/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
  export LIBRARY_PATH="$_sophy_lib${LIBRARY_PATH:+:$LIBRARY_PATH}"
  export GI_TYPELIB_PATH="$_sophy_lib/girepository-1.0${GI_TYPELIB_PATH:+:$GI_TYPELIB_PATH}"
  export LD_LIBRARY_PATH="$_sophy_lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export PATH="$_sophy_prefix/bin:$PATH"
  export CC=/usr/bin/cc CXX=/usr/bin/c++
  if [[ "$_sophy_arch" == x86_64-linux-gnu ]]; then
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/cc
  fi
  unset _sophy_prefix _sophy_arch _sophy_lib
fi
