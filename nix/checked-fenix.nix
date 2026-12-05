{
  fenix,
  isLinux,
  lib,
  system,
}:
let
  packages = fenix.packages.${system};

  rpathPatch = ''patchelf --set-rpath $out/lib "$file"'';

  # patchelf can leave a partial file on failure.
  checkRpathPatch =
    command:
    if isLinux then
      assert lib.assertMsg (lib.hasInfix "${rpathPatch} || true" command)
        "Fenix changed how it patches RPATHs; recheck the toolchain error handling";
      lib.replaceStrings [ "${rpathPatch} || true" ] [ "${rpathPatch} || exit 1" ] command
    else
      command;
in
fenix
// {
  packages = fenix.packages // {
    ${system} = packages // {
      combine =
        components:
        (packages.combine components).overrideAttrs (old: {
          # lndir can report ENOSPC but still succeed, leaving a partial toolchain.
          buildCommand = ''
            set -eo pipefail
            ${checkRpathPatch old.buildCommand}

            for component in ${lib.escapeShellArgs components}; do
              find "$component" \( -type f -o -type l \) -print0 |
                while IFS= read -r -d "" file; do
                  relative="''${file#"$component"/}"
                  if [[ ! -e "$out/$relative" ]]; then
                    printf 'Incomplete Fenix toolchain: missing %s from %s\n' "$relative" "$component" >&2
                    exit 1
                  fi
                done
            done
          '';
        });
    };
  };
}
