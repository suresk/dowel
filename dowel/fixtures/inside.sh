#!/bin/sh
# Runs inside the container (see build.sh). Compiles src/ into obj/, records what
# readelf says about each object, and links each program in programs.txt with GNU
# ld, recording what the executable does and what readelf says about it.
set -eu
rm -rf obj oracle && mkdir obj oracle
gcc="gcc -O2 -fno-stack-protector -c"
clang="clang -O2 -fno-stack-protector -c"

# Chapter 10: main and 3,100 more global functions, enough to make GNU ld's
# hash table of names grow (at 3,038 globals), generated rather than kept.
{
    printf '\t.text\n\t.globl main\nmain:\txorl %%eax, %%eax\n\tret\n'
    i=0
    while [ $i -lt 3100 ]; do
        printf '\t.globl g%d\ng%d:\tret\n' $i $i
        i=$((i + 1))
    done
    printf '\t.section .note.GNU-stack,"",@progbits\n'
} > /tmp/many.s
as -o obj/many.o /tmp/many.s

for s in src/*.s; do
    n=$(basename "$s" .s)
    as -o "obj/$n.o" "$s"
done
as -mrelax-relocations=no -o obj/got_norelax.o src/got_norelax.s

for c in src/*.c; do
    n=$(basename "$c" .c)
    $gcc -o "obj/$n.o" "$c"                         # Debian's default: -fPIE
done
for n in main lib data symbols absolute; do
    $gcc -fno-pic -o "obj/$n.nopic.o" "src/$n.c"    # absolute addresses
done
for n in symbols common1 common2 common3 common_x; do
    $gcc -fcommon -o "obj/$n.common.o" "src/$n.c"   # tentative definitions
done
$gcc -fPIC -fno-plt -o obj/extern_data.noplt.o src/extern_data.c
for n in cet_main cet_lib; do
    $gcc -fcf-protection -o "obj/$n.cet.o" "src/$n.c"  # with a GNU property note
done
for n in answer hello extern_data symbols tls_main; do
    $clang -o "obj/$n.clang.o" "src/$n.c"
done
# Chapter 16: the TLS models a shared library's code uses (general and local
# dynamic), and the same through the GOT instead of the PLT.
for n in tls_main tls_lib; do
    $gcc -fPIC -o "obj/$n.pic.o" "src/$n.c"
    $gcc -fPIC -fno-plt -o "obj/$n.noplt.o" "src/$n.c"
done
$clang -fPIC -o obj/tls_main.clang.pic.o src/tls_main.c
for n in merge1 merge2; do
    $clang -fno-pic -o "obj/$n.clang.nopic.o" "src/$n.c"
done

# The archives (Chapters 13 and 14). D: no dates, owners or modes in them.
for c in src/lib/*.c; do
    n=$(basename "$c" .c)
    $gcc -o "obj/$n.o" "$c"
done
(cd obj && ar rcsD libmath.a square.o cube.o unused.o \
    a_member_with_a_long_name.o count.o)
(cd obj && ar rcsD libping.a ping.o back.o && ar rcsD libpong.a pong.o)
(cd obj && ar rcsD libweak.a weak_a.o weak_b.o)
$gcc -fcommon -o obj/use_count.common.o src/use_count.c

# Chapter 18: a section per function and per variable, for --gc-sections.
for c in src/gc/*.c; do
    n=$(basename "$c" .c)
    $gcc -ffunction-sections -fdata-sections -o "obj/$n.o" "$c"
done
for a in obj/*.a; do
    n=$(basename "$a" .a)
    nm --print-armap "$a" > "oracle/$n.nm"  # the index, then each member's symbols
done

for o in obj/*.o; do
    n=$(basename "$o" .o)
    readelf -W -h -S -s -r "$o" > "oracle/$n.readelf"
done

# Chapter 19: what -y (--trace-symbol) says, and a link map (-Map).
(cd obj && ld -o /tmp/traced -y cube -y square -y nothing start.o use_math.o libmath.a) \
    2> oracle/archive.ld.y
(cd obj && ld -o /tmp/traced -y bump -y counter start.o main.o lib.o) 2> oracle/main_lib.ld.y
(cd obj && ld -o /tmp/mapped -Map=/tmp/archive.map start.o use_math.o libmath.a)
cp /tmp/archive.map oracle/archive.ld.map

# programs.txt, programs_gc.txt and programs_apart.txt: one program per line, "name: object object ...", where an
# argument that starts with - is an option for ld.
while IFS=: read -r name objects; do
    case "$name" in ''|'#'*) continue ;; esac
    exe=/tmp/$name
    set +e
    # -t -t: list each input as ld loads it, and each archive member.
    (cd obj && ld -t -t -o "$exe" $objects) > "/tmp/$name.trace" \
        2> "oracle/$name.ld.stderr"
    linked=$?
    set -e
    if [ $linked -ne 0 ]; then
        echo "$linked" > "oracle/$name.ld.status"
        continue
    fi
    # Keep what ld said if it said anything (--print-gc-sections).
    [ -s "oracle/$name.ld.stderr" ] || rm "oracle/$name.ld.stderr"
    case " $objects " in
        *.a\ *|*" -l"*) cp "/tmp/$name.trace" "oracle/$name.ld.trace" ;;
    esac
    set +e
    "$exe" > "oracle/$name.ld.stdout"
    echo "$?" > "oracle/$name.ld.exit"
    set -e
    readelf -W -h -l -S -s "$exe" > "oracle/$name.ld.readelf"
    loaded=".text .rodata .data .eh_frame"
    case "$name" in
        *_pie) # Chapter 21: the dynamic section and relocations too.
            readelf -W -d -r "$exe" > "oracle/$name.ld.dynamic"
            loaded="$loaded .hash .gnu.hash .dynsym .dynstr .rela.dyn .dynamic" ;;
    esac
    for section in $loaded; do
        if objcopy -O binary --only-section=$section "$exe" /tmp/contents 2>/dev/null \
            && [ -s /tmp/contents ]; then
            od -An -v -tx1 /tmp/contents > "oracle/$name.ld$section.hex"
        fi
    done
    # The tables that aren't loaded, which objcopy -O binary leaves out,
    # read at the offset and size readelf gives for each.
    for section in .symtab .strtab .shstrtab .comment .note.gnu.property \
            .note.gnu.build-id .got .got.plt; do
        set -- $(readelf -W -S "$exe" | sed 's/^ *\[ *[0-9]*\]//' \
            | awk -v s=$section '$1 == s { print $4, $5 }')
        if [ $# -eq 2 ]; then
            od -An -v -tx1 -j $((0x$1)) -N $((0x$2)) "$exe" \
                > "oracle/$name.ld$section.hex"
        fi
    done
    # A hash of the whole file, to compare dowel's with.
    sha1sum "$exe" | cut -d' ' -f1 > "oracle/$name.ld.sha1"
    # The whole file, for the programs with a build ID, which is a hash of
    # nearly all of it.
    case " $objects " in
        *" --build-id "*) od -An -v -tx1 "$exe" > "oracle/$name.ld.hex" ;;
    esac
    # The disassembly, without the two lines that name the file.
    objdump -d "$exe" | tail -n +3 > "oracle/$name.ld.objdump"
done <<EOF
$(cat programs.txt programs_gc.txt programs_apart.txt programs_pie.txt)
EOF

# Part V: musl's shared C library, and a program linked against it the way
# musl-gcc links one (with crt1.o, as a non-PIE), recorded for Chapters 22-24.
musl=/usr/lib/x86_64-linux-musl
readelf -W -h -d --dyn-syms $musl/libc.so > oracle/libc.so.readelf
for c in src/musl_dyn/*.c; do
    name=$(basename "$c" .c)
    # Chapter 24's programs call through the PLT; Chapter 22's don't.
    case $name in *_plt) noplt= ;; *) noplt=-fno-plt ;; esac
    # dyn_address's code is not position-independent (Chapter 24), so
    # there is no PIE of it.
    case $name in
        dyn_address) pic=-fno-pie noplt=; variants='"" _now' ;;
        *) pic=; variants='"" _now _pie' ;;
    esac
    musl-gcc -O2 -fno-stack-protector $noplt $pic -c -o "obj/$name.o" "$c"
    readelf -W -h -S -s -r "obj/$name.o" > "oracle/$name.readelf"
    # As built, lazily bound; with -z now (Chapter 24); and as a PIE.
    eval "set -- $variants"
    for variant in "$@"; do
        case $variant in
            _now) flags="-z now"; crt=crt1.o ;;
            _pie) flags="-pie"; crt=Scrt1.o ;;
            *) flags=; crt=crt1.o ;;
        esac
        out=$name$variant
        ld $flags -dynamic-linker /lib/ld-musl-x86_64.so.1 -o "/tmp/$out" \
            $musl/$crt $musl/crti.o "obj/$name.o" $musl/libc.so $musl/crtn.o
        "/tmp/$out" > "oracle/$out.ld.stdout" && echo 0 > "oracle/$out.ld.exit" \
            || echo $? > "oracle/$out.ld.exit"
        readelf -W -h -l -S -s -d -r --dyn-syms "/tmp/$out" > "oracle/$out.ld.readelf"
        sha1sum "/tmp/$out" | cut -d' ' -f1 > "oracle/$out.ld.sha1"
        objdump -d "/tmp/$out" | tail -n +3 > "oracle/$out.ld.objdump"
        for section in .hash .gnu.hash .dynsym .dynstr .rela.dyn .rela.plt .plt \
                .plt.got .got .got.plt .dynamic .eh_frame; do
            rm -f "oracle/$out.ld$section.hex"
            objcopy -O binary --only-section=$section "/tmp/$out" /tmp/section \
                && [ -s /tmp/section ] \
                && od -An -v -tx1 /tmp/section > "oracle/$out.ld$section.hex"
        done
    done
done

# Chapter 25: programs for glibc's libc.so, linked as gcc links them, less
# what dowel doesn't do (--eh-frame-hdr, --hash-style=gnu, --as-needed,
# -lgcc). -lc finds libc.so, a script naming libc.so.6, libc_nonshared.a
# and, as needed, ld-linux-x86-64.so.2.
glibc=/usr/lib/x86_64-linux-gnu
gcclib=/usr/lib/gcc/x86_64-linux-gnu/12
for c in src/glibc/*.c; do
    name=$(basename "$c" .c)
    # A *_nopie program is built and linked as gcc -no-pie does.
    case $name in
        *_nopie) pic=-fno-pie pie= crt=crt1.o begin=crtbegin.o end=crtend.o ;;
        *) pic= pie=-pie crt=Scrt1.o begin=crtbeginS.o end=crtendS.o ;;
    esac
    gcc -O2 $pic -c -o "obj/$name.o" "$c"
    readelf -W -h -S -s -r "obj/$name.o" > "oracle/$name.readelf"
    ld $pie -dynamic-linker /lib64/ld-linux-x86-64.so.2 -o "/tmp/$name" \
        $glibc/$crt $glibc/crti.o $gcclib/$begin "obj/$name.o" \
        -L$glibc -lc $gcclib/$end $glibc/crtn.o
    "/tmp/$name" > "oracle/$name.ld.stdout" && echo 0 > "oracle/$name.ld.exit" \
        || echo $? > "oracle/$name.ld.exit"
    readelf -W -h -l -S -s -d -r -V --dyn-syms "/tmp/$name" > "oracle/$name.ld.readelf"
    sha1sum "/tmp/$name" | cut -d' ' -f1 > "oracle/$name.ld.sha1"
    objdump -d "/tmp/$name" | tail -n +3 > "oracle/$name.ld.objdump"
    for section in .hash .gnu.hash .dynsym .dynstr .gnu.version .gnu.version_r \
            .rela.dyn .rela.plt .plt .plt.got .got .got.plt .dynamic .eh_frame; do
        rm -f "oracle/$name.ld$section.hex"
        objcopy -O binary --only-section=$section "/tmp/$name" /tmp/section \
            && [ -s /tmp/section ] \
            && od -An -v -tx1 /tmp/section > "oracle/$name.ld$section.hex"
    done
done

{
    gcc --version | head -1
    clang --version | head -1
    ld --version | head -1
} > oracle/VERSIONS

# Chapter 17: programs for musl's static C library, linked the way musl-gcc
# links them. musl's files stay in the image (see `cargo xtask musl`); the
# oracle records what ld made of them.
musl=/usr/lib/x86_64-linux-musl
for c in src/musl/*.c; do
    name=$(basename "$c" .c)
    musl-gcc -O2 -fno-stack-protector -c -o "obj/$name.o" "$c"
    readelf -W -h -S -s -r "obj/$name.o" > "oracle/$name.readelf"
    exe=/tmp/$name
    ld -t -t -static -o "$exe" $musl/crt1.o $musl/crti.o "obj/$name.o" \
        $musl/libc.a $musl/crtn.o > "oracle/$name.ld.trace"
    "$exe" > "oracle/$name.ld.stdout" && echo 0 > "oracle/$name.ld.exit" \
        || echo $? > "oracle/$name.ld.exit"
    readelf -W -h -l -S -s "$exe" > "oracle/$name.ld.readelf"
    sha1sum "$exe" | cut -d' ' -f1 > "oracle/$name.ld.sha1"
    objdump -d "$exe" | tail -n +3 > "oracle/$name.ld.objdump"
    for section in .text .rodata .data .eh_frame; do
        objcopy -O binary --only-section=$section "$exe" /tmp/section \
            && od -An -v -tx1 /tmp/section > "oracle/$name.ld$section.hex"
    done
    # Chapter 18: the same link with --gc-sections, as "<name>_gc".
    gc=${name}_gc
    ld -static --gc-sections --print-gc-sections -o "/tmp/$gc" $musl/crt1.o \
        $musl/crti.o "obj/$name.o" $musl/libc.a $musl/crtn.o \
        2> "oracle/$gc.ld.stderr"
    "/tmp/$gc" > "oracle/$gc.ld.stdout" && echo 0 > "oracle/$gc.ld.exit" \
        || echo $? > "oracle/$gc.ld.exit"
    readelf -W -h -l -S -s "/tmp/$gc" > "oracle/$gc.ld.readelf"
    sha1sum "/tmp/$gc" | cut -d' ' -f1 > "oracle/$gc.ld.sha1"
    wc -c < "/tmp/$gc" | tr -d ' ' > "oracle/$gc.ld.size"
    wc -c < "$exe" | tr -d ' ' > "oracle/$name.ld.size"
    for section in .text .rodata .data .eh_frame; do
        objcopy -O binary --only-section=$section "/tmp/$gc" /tmp/section \
            && od -An -v -tx1 /tmp/section > "oracle/$gc.ld$section.hex"
    done    # Chapter 21 (not yet implemented in dowel): the same program as a static
    # PIE, as "<name>_pie", linked the way musl-gcc -static-pie links it.
    pie=${name}_pie
    ld -static -pie --no-dynamic-linker -z text -o "/tmp/$pie" $musl/rcrt1.o \
        $musl/crti.o "obj/$name.o" $musl/libc.a $musl/crtn.o
    "/tmp/$pie" > "oracle/$pie.ld.stdout" && echo 0 > "oracle/$pie.ld.exit" \
        || echo $? > "oracle/$pie.ld.exit"
    readelf -W -h -l -S -s -d -r "/tmp/$pie" > "oracle/$pie.ld.readelf"
    sha1sum "/tmp/$pie" | cut -d' ' -f1 > "oracle/$pie.ld.sha1"
    for section in .hash .gnu.hash .dynamic .got .got.plt .data.rel.ro; do
        objcopy -O binary --only-section=$section "/tmp/$pie" /tmp/section \
            && od -An -v -tx1 /tmp/section > "oracle/$pie.ld$section.hex"
    done
done
