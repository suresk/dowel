#!/bin/sh
# Chapter 20's scoreboard, run inside the fixture image by `cargo xtask
# scoreboard`, with /sb mounted: /sb/src holds the downloaded sources (their
# hashes already checked), /sb/dowel a Linux build of dowel. Builds Lua and
# zlib's minigzip against musl, links each with GNU ld, lld and dowel, runs
# each result, and writes one line per link to /sb/results.txt:
#   program linker status size median_us sha256 runs
# Every number here is a measurement; nothing checks it against a target.
set -eu
musl=/usr/lib/x86_64-linux-musl
cc="musl-gcc -O2 -fno-stack-protector"
runs=${RUNS:-11}
rm -rf /tmp/sb && mkdir -p /tmp/sb /sb/out
cd /tmp/sb
tar xzf /sb/src/lua-5.4.7.tar.gz
tar xzf /sb/src/zlib-1.3.1.tar.gz

# Lua as its makefile builds it: liblua.a of the core and libraries, then lua.o.
(
    cd lua-5.4.7/src
    for c in *.c; do
        [ "$c" = luac.c ] && continue
        $cc -std=gnu99 -DLUA_COMPAT_5_3 -DLUA_USE_POSIX -c "$c"
    done
    ar rcs liblua.a $(ls *.o | grep -v '^lua.o$')
)
# zlib: libz.a, and test/minigzip.c.
(
    cd zlib-1.3.1
    for c in adler32 crc32 deflate infback inffast inflate inftrees trees zutil \
        compress uncompr gzclose gzlib gzread gzwrite; do
        $cc -D_LARGEFILE64_SOURCE=1 -DHAVE_HIDDEN -c "$c.c"
    done
    ar rcs libz.a *.o
    $cc -I. -c test/minigzip.c -o minigzip.o
)
mkdir -p /sb/obj
cp lua-5.4.7/src/lua.o lua-5.4.7/src/liblua.a zlib-1.3.1/minigzip.o \
    zlib-1.3.1/libz.a /sb/obj/

# The same again with gcc for glibc (Chapter 25), position-independent as
# gcc builds by default, into /sb/obj/glibc.
mkdir -p /sb/obj/glibc /tmp/sb/glibc
(
    cd /tmp/sb/glibc
    tar xzf /sb/src/lua-5.4.7.tar.gz
    tar xzf /sb/src/zlib-1.3.1.tar.gz
    cd lua-5.4.7/src
    for c in *.c; do
        [ "$c" = luac.c ] && continue
        gcc -O2 -std=gnu99 -DLUA_COMPAT_5_3 -DLUA_USE_POSIX -c "$c"
    done
    ar rcs liblua.a $(ls *.o | grep -v '^lua.o$')
    cp lua.o liblua.a /sb/obj/glibc/
    cd ../../zlib-1.3.1
    for c in adler32 crc32 deflate infback inffast inflate inftrees trees zutil \
        compress uncompr gzclose gzlib gzread gzwrite; do
        gcc -O2 -D_LARGEFILE64_SOURCE=1 -DHAVE_HIDDEN -c "$c.c"
    done
    ar rcs libz.a *.o
    gcc -O2 -I. -c test/minigzip.c -o minigzip.o
    cp minigzip.o libz.a /sb/obj/glibc/
)
glibc=/usr/lib/x86_64-linux-gnu
gcclib=/usr/lib/gcc/x86_64-linux-gnu/12

# The command each linker is given: musl-gcc's static link line, or for
# lua.dyn and minigzip.dyn (Chapter 22), its link line against libc.so;
# for lua.glibc and minigzip.glibc (Chapter 25), gcc's against glibc, less
# the options dowel doesn't take (--build-id, --eh-frame-hdr, --as-needed).
inputs() {
    case $1 in
        lua.glibc) echo "$glibc/Scrt1.o $glibc/crti.o $gcclib/crtbeginS.o" \
            "/sb/obj/glibc/lua.o /sb/obj/glibc/liblua.a -L$glibc -lm -lc" \
            "$gcclib/crtendS.o $glibc/crtn.o"; return ;;
        minigzip.glibc) echo "$glibc/Scrt1.o $glibc/crti.o $gcclib/crtbeginS.o" \
            "/sb/obj/glibc/minigzip.o /sb/obj/glibc/libz.a -L$glibc -lc" \
            "$gcclib/crtendS.o $glibc/crtn.o"; return ;;
    esac
    case $1 in
        lua*) echo "$musl/crt1.o $musl/crti.o /sb/obj/lua.o /sb/obj/liblua.a" ;;
        minigzip*)
            echo "$musl/crt1.o $musl/crti.o /sb/obj/minigzip.o /sb/obj/libz.a" ;;
    esac
    case $1 in
        *.dyn) echo "$musl/libc.so $musl/crtn.o" ;;
        *) echo "$musl/libc.a $musl/crtn.o" ;;
    esac
}
linker() {
    case $2 in
        *.dyn) how="-dynamic-linker /lib/ld-musl-x86_64.so.1" ;;
        *.glibc) how="-pie -dynamic-linker /lib64/ld-linux-x86-64.so.2" ;;
        *) how=-static ;;
    esac
    case $1 in
        ld) echo "ld $how" ;;
        lld) echo "ld.lld $how" ;;
        dowel) echo "/sb/dowel $how" ;;
    esac
}
# Whether the program works: Lua runs a script, minigzip round-trips a file.
check() {
    case $1 in
        lua*)
            [ "$("$2" -e 'local t = {} for i = 1, 1000 do t[i] = i * i end
                local s = 0 for _, v in ipairs(t) do s = s + v end
                local co = coroutine.wrap(function(a) coroutine.yield(a + 1) end)
                print(s, co(41), ("dowel"):upper(),
                    string.format("%.3f", math.pi))')" \
                = "$(printf '333833500\t42\tDOWEL\t3.142')" ]
            ;;
        minigzip*)
            cat /sb/obj/lua.o /sb/obj/liblua.a > /tmp/sb/data
            "$2" -c < /tmp/sb/data | "$2" -d -c | cmp -s - /tmp/sb/data
            ;;
    esac
}
now() { date +%s%N; }

: > /sb/results.txt
for program in lua minigzip lua.dyn minigzip.dyn lua.glibc minigzip.glibc; do
    for l in ld lld dowel; do
        out=/sb/out/$program.$l
        times=""
        status=ok
        i=0
        while [ $i -lt "$runs" ]; do
            start=$(now)
            if ! $(linker $l $program) -o "$out" $(inputs $program) \
                2> "/sb/out/$program.$l.stderr"
            then
                status=refused
                break
            fi
            times="$times $(( ($(now) - start) / 1000 ))"
            i=$((i + 1))
        done
        if [ $status = ok ]; then
            check $program "$out" || status=wrong
            size=$(stat -c %s "$out")
            sum=$(sha256sum "$out" | cut -c1-16)
            middle=$(( (runs + 1) / 2 ))
            median=$(echo $times | tr ' ' '\n' | sort -n | sed -n "${middle}p")
        else
            size=- sum=- median=-
        fi
        echo "$program $l $status $size $median $sum $runs" >> /sb/results.txt
    done
done
cat /sb/results.txt
