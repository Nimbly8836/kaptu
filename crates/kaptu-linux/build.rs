fn main() {
    #[cfg(target_os = "linux")]
    {
        if let Err(err) = pkg_config::Config::new()
            .atleast_version("0.6")
            .probe("gtk-layer-shell-0")
        {
            panic!(
                "gtk-layer-shell-0 development library not found via pkg-config ({err}). \
                 On Arch/Omarchy install it with: sudo pacman -S gtk-layer-shell"
            );
        }
        if let Err(err) = pkg_config::Config::new().probe("gtk+-3.0") {
            panic!("gtk+-3.0 not found via pkg-config ({err})");
        }
    }
}
