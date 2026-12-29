#!/bin/sh
# Fetches the sample Altium files used by the tests into corpus/ (not committed).
# Each source is pinned to a commit so results are repeatable.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
corpus="$root/corpus"
mkdir -p "$corpus"

# only FOLDER PATTERN...
# Not as arguments, because Git's shell on Windows turns those with a slash in front into its own paths.
only() {
    folder=$1
    shift
    printf '%s\n' "$@" | git -C "$folder" sparse-checkout set --no-cone --stdin
}

# fetch NAME URL COMMIT PATTERN...   (patterns as in .gitignore)
fetch() {
    name=$1 url=$2 commit=$3
    shift 3
    dest="$corpus/$name"
    if [ "$(git -C "$dest" rev-parse HEAD 2>/dev/null || true)" = "$commit" ]; then
        # In case this script asks for more files than it did last time.
        only "$dest" "$@"
        echo "$name: up to date"
        return
    fi
    if [ -e "$dest" ]; then
        echo "$name: $dest exists but is not at $commit; move it away and run again" >&2
        exit 1
    fi
    echo "$name: fetching $commit"
    git init -q "$dest"
    git -C "$dest" remote add origin "$url"
    only "$dest" "$@"
    git -C "$dest" fetch -q --depth 1 --filter=blob:none origin "$commit"
    git -C "$dest" checkout -q --detach FETCH_HEAD
}

# MIT licensed.
fetch altiumsharp https://github.com/issus/AltiumSharp.git \
    544728d4aad1cc7fc4a484b49e4baeae5622e0b8 \
    /TestData/ /src/OriginalCircuit.Altium/Templates/ /LICENSE

# Real projects, all MIT licensed. Only the Altium files and the licence.
# project NAME REPOSITORY COMMIT PATTERN...
# Some files end in .PCBLIB, say. Without both cases Git would leave those out on Linux, but not on other systems.
project() {
    name=$1 repository=$2 commit=$3
    shift 3
    fetch "$name" "https://github.com/$repository.git" "$commit" \
        '*.[Pp][Rr][Jj][Pp][Cc][Bb]' '*.[Ss][Cc][Hh][Dd][Oo][Cc]' '*.[Pp][Cc][Bb][Dd][Oo][Cc]' \
        '*.[Ss][Cc][Hh][Ll][Ii][Bb]' '*.[Pp][Cc][Bb][Ll][Ii][Bb]' '*.[Ii][Nn][Tt][Ll][Ii][Bb]' \
        '/LICENSE*' "$@"
}
project odrive odriverobotics/ODriveHardware 079f30ac58f193226fcc552e4d6ba24553027ee1
project usb2can rm-controls/rm_usb2can d1b1335065ebdc5208f7ab43b1d73c406fbe0e91
# With what Altium exported for making the boards: Gerbers, drill files, pick and place.
project lorabug OpenChirp/LoRaBug a6c35323bd2f560d3068d2bbe08ab8e84bf242f0 \
    '/Project Outputs for LoRaBugBoard/' '!*.zip'
project snes-tap defparam/snes-tap 077a5c6763dcb347dad2b30f85d84aebaf9b1488

# Boards with internal planes, and what Altium plotted for those planes. One of them is a whole project
# with two variants, and the lists of parts that Altium made for each. The licence is MIT, or that of
# KiCad's libraries, as one likes. The repository is large, so only these files.
fetch oak https://github.com/luxonis/oak-hardware.git \
    0df22b26389f14305365ea69a5eaf1f9565bb56a \
    '/LICENSE' \
    '/BG0250TG_DepthAI_Mono_Camera/**/BG0250TG.PcbDoc' '/BG0250TG_DepthAI_Mono_Camera/**/*.GP[0-9]' \
    '/DD2090FFC_DepthAI_4-camera_FFC/**/DD2090_4CAM_FFC.PcbDoc' \
    '/DD2090FFC_DepthAI_4-camera_FFC/**/*.GP[0-9]' \
    '/DD2090FFC_DepthAI_4-camera_FFC/PCB/*.PrjPcb' '/DD2090FFC_DepthAI_4-camera_FFC/PCB/*.SchDoc' \
    '/DD2090FFC_DepthAI_4-camera_FFC/**/Pick Place/*.csv' \
    '/OAK-T/EL6905_OAK-T_Power-board/**/EL6905.PcbDoc' '/OAK-T/EL6905_OAK-T_Power-board/**/*.GP[0-9]'

# Boards with cutouts, and panels together with the boards that they repeat. Apache 2.0, MIT, Apache 2.0, MIT.
fetch kuksa https://github.com/eclipse-kuksa/kuksa-hardware.git \
    d20471a64a508959aa48063dd91c1130eddf3571 \
    '/LICENSE' '/Hardware_v1/hardware/Altium/1fach_Nutzen.PcbDoc' \
    '/EDA/PiOBD_CM4_MultiBoard_V1.1/TopBoard/CANOPi_Topboard*.PcbDoc'
fetch can-bus https://github.com/VikingMotorsports/CAN-Bus-Capstone.git \
    b0e7908fa80766a58d636aaf631b69ec211a9f50 \
    '/LICENSE' '/Accumulator Shelf Board/AccShelf.PcbDoc'
fetch hyperion https://github.com/AlbertaSat/ex2_hyperion_solar_panel_hardware.git \
    8860d493125f0cea17049e519a6e9751b4dd9422 \
    '/LICENSE' '/PCB_Design_Files/ExAlta2SolarPanels/Port_Deployable/*.PcbDoc'
fetch lorawan https://github.com/lucasliano/lorawan_cubesat.git \
    f71253db386db7639bcb3aac60e31eb931e3457b \
    '/LICENSE.txt' '/HW/lorawan_gateway/panel.PcbDoc' '/HW/lorawan_gateway/pci_104.PcbDoc'

# The tests inherited from altiumrs look for a testdata/ directory.
[ -e "$root/testdata" ] || ln -s corpus/altiumsharp/TestData "$root/testdata"
if [ ! -e "$root/testdata/DAC.SchDoc" ]; then
    echo "testdata/ doesn't lead to the samples in corpus/altiumsharp" >&2
    exit 1
fi
