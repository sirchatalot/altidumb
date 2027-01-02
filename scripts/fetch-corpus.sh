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

# Large, modern boards, for tests/more_samples.rs. They are apart in corpus/more, because nearly every other test
# goes through all files elsewhere in corpus/, which would take several times as long with these.

# CERN-OHL-S 2.0.
project more/pi-mx8 OV-Tech-GmbH/Pi.MX8 25bef74335cf939554c54e5a5aa8ff00191458be '/01_Electronics/LICENSE'
# CC BY 4.0. A user found it slow to edit.
project more/titan jsloan256/titan 015399f62680a524f9cd8b7144e4a87863364a6e

sha() {
    (sha256sum "$1" 2>/dev/null || shasum -a 256 "$1") | cut -d' ' -f1
}

# archive NAME URL SHA256
# Only the Altium files of a zip file. These come from the projects' own servers, which may be down, and one test
# has to do without them then.
archive() {
    dest="$corpus/more/$1"
    if [ "$(cat "$dest/.sha256" 2>/dev/null || true)" = "$3" ]; then
        echo "more/$1: up to date"
        return
    fi
    echo "more/$1: fetching"
    zip="$corpus/more/$1.zip"
    if ! curl -sSfL --retry 2 -o "$zip" "$2"; then
        echo "more/$1: left out, because its server doesn't answer" >&2
        rm -f "$zip"
        return
    fi
    sum=$(sha "$zip")
    if [ "$sum" != "$3" ]; then
        echo "more/$1: the file at $2 isn't the one we know" >&2
        rm -f "$zip"
        exit 1
    fi
    mkdir -p "$dest"
    if command -v unzip > /dev/null; then
        unzip -q -o "$zip" '*.[Pp][Rr][Jj][Pp][Cc][Bb]' '*.[Ss][Cc][Hh][Dd][Oo][Cc]' '*.[Pp][Cc][Bb][Dd][Oo][Cc]' -d "$dest"
    else
        # The shell of Git for Windows has no unzip, but the tar that comes with Windows reads zip files.
        "${SYSTEMROOT:-C:/Windows}/System32/tar.exe" -xf "$(cygpath -w "$zip")" -C "$(cygpath -w "$dest")" \
            --include '*.[Pp][Rr][Jj][Pp][Cc][Bb]' --include '*.[Ss][Cc][Hh][Dd][Oo][Cc]' \
            --include '*.[Pp][Cc][Bb][Dd][Oo][Cc]'
    fi
    rm -f "$zip"
    echo "$3" > "$dest/.sha256"
}
# Novena, an open laptop. CC BY-SA 3.0. https://www.kosagi.com/w/index.php?title=Novena_PVT_Design_Source
novena=https://bunniefoo.com/novena
archive novena $novena/pvt2_release/novena_pvt2.zip \
    a8322aaa3147044ae3dbaf229de44980b92d9ec920f20d50e140769281ff5b4c
archive novena-battery $novena/senoko_pvt1_altium.zip \
    755b578c1e12d7c2388661224e49c22ace98e02badd4da541377850094414020
archive novena-display $novena/pvt1_release/eDP_adapter_dvt1_source.zip \
    45e60be85be16b592a595a1392559cab04c21374709b241fa4635fe2784a0c27
archive novena-breakout $novena/pvt2_release/source-gpbb-pvt1.zip \
    2574997fc0cd04b3376ec43f6f599c2ddf55d8102ccab4867ec41221203dbb2e
# foxBMS 2, battery management. CC BY 4.0. https://iisb-foxbms.iisb.fraunhofer.de/foxbms/gen2/
foxbms=https://iisb-foxbms.iisb.fraunhofer.de/foxbms/gen2/hardware/release
archive foxbms-slave $foxbms/slave-18-ltc-ltc6813-1-v1.1.6.zip \
    8a6535879f220aa4181776dd2c52f9ca16fe5dd3586ba09530a3356ed8c03495
archive foxbms-interface $foxbms/interface-ltc-ltc6820-v1.0.3.zip \
    3e33c296218f3005bd7c151064928b873d29327b4cea16c6ba10aea6b6168d4e

# KiCad projects, for importing them. Cynthion has the licence CERN-OHL-P 2.0, and the baseboard Apache 2.0.
fetch kicad/cynthion https://github.com/greatscottgadgets/cynthion-hardware.git \
    40cbd9df5fc5237e8046e6e7c6f387bdbd8d226e \
    '*.kicad_pcb' '*.kicad_sch' '*.kicad_pro' '*.kicad_sym' '/LICENSE*'
fetch kicad/jetson https://github.com/antmicro/jetson-nano-baseboard.git \
    d8d0b2d71ab4cc4bcdb204a09f78be40d4c8cda3 \
    '*.kicad_pcb' '*.kicad_sch' '*.kicad_pro' '/LICENSE*'

# A board with Draftsman documents. BSD-2-Clause. Git only has pointers to these files, so they are fetched one by one.
expander=https://media.githubusercontent.com/media/sstallion/PCB-PiDP11IOExpander/d97b81645091da8404661b37f75e4872c1788f79
plain=https://raw.githubusercontent.com/sstallion/PCB-PiDP11IOExpander/d97b81645091da8404661b37f75e4872c1788f79
# single URL SHA256 [NAME]
single() {
    dest="$corpus/more/draftsman/${3:-$(basename "$1")}"
    if [ -e "$dest" ] && [ "$(sha "$dest")" = "$2" ]; then return; fi
    mkdir -p "$corpus/more/draftsman"
    echo "Fetching ${dest#"$corpus/"}"
    curl -sSfL -o "$dest" "$1"
    if [ "$(sha "$dest")" != "$2" ]; then
        rm -f "$dest"
        echo "$1 isn't the file it was" >&2
        exit 1
    fi
}
single $expander/PiDP11IOExpander_Assembly.PCBDwf \
    4def7c99163b06d43f66af0395adab2e2220245b9b7959b206eca032d9bab1de
single $expander/PiDP11IOExpander_Fabrication.PCBDwf \
    973fe49867cb7fa4ade210609e5533910c2db6732a5009ba868031b6a53e3b04
single $expander/PiDP11IOExpander.PcbDoc \
    1ff7234670ec5e20092d23ecf0cd5e7380e842ef7efff2b5cb992f53f84c9c69
single $expander/PiDP11IOExpander.SchDoc \
    8555c4ece52cebd911b6152bd211d4e8b7dc59f003fc5a031e1c7d525ff4325d
single $plain/PCB-PiDP11IOExpander.PrjPcb \
    ede24d715cf83b91bb0d0e86a0f747d315de0f036bb9309a6e7e29c451e6a359
single $plain/LICENSE.txt \
    e674987b814a916942827f069fbee613ea36fa6a922c4fc006c28b2d8398c902
# Drawings that are on GitHub together with the PDF file that Altium made of them, from which the tests have their numbers.
# The first three are under the MIT licence, and the last is under CC-BY-4.0.
raw=https://raw.githubusercontent.com
single $raw/greasemonkey-btbm/Tekprobe-USB-power-supply/c7bea5ef49f258c316396defd8ef461a4c34d686/tekprobe.PCBDwf \
    4e25f97642ff79c4d6c19d7fb17b9ff01ceb5e16c80cd2b91b92898301afffbe
single $raw/iDiontep/resume/6446f4155da341d1b020c9c33644201b4224b643/communication/communication/%D0%A2%D0%93%D0%A6%D0%95.468352.001%D0%A1%D0%91.PCBDwf \
    f4e7581832a25260422b09ed570111ce69cd18915aae311a3c6b5cbe969d73c3 round.PCBDwf
single $raw/S-LABc/Adapter-USB-DMX512/615f129c9c66e24518b4fe2190cf3309b6ece448/Altium_Designer_Project/%D0%A1%D0%B1%D0%BE%D1%80%D0%BE%D1%87%D0%BD%D1%8B%D0%B9%20%D1%87%D0%B5%D1%80%D1%82%D0%B5%D0%B6.PCBDwf \
    5ec00d0ef9d56df2ea6f6f16d998c766efda6de2a97b8ee2c401bdd38e053edc old.PCBDwf
single $raw/pulp-platform/fmc_peripheral_boards/1ff1a355e40f7ae7603f338f9eccd2965f5f5211/04_Expansion_Modules/uSD_Module/uSD_Module_fabrication.PCBDwf \
    2363978ff8b0ab82bbd43182626c2451ba2fa2cad27865046b706b569febfa15

# The tests inherited from altiumrs look for a testdata/ directory.
[ -e "$root/testdata" ] || ln -s corpus/altiumsharp/TestData "$root/testdata"
if [ ! -e "$root/testdata/DAC.SchDoc" ]; then
    echo "testdata/ doesn't lead to the samples in corpus/altiumsharp" >&2
    exit 1
fi
