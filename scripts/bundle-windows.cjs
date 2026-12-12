// Stage a standalone Windows x64 application using the same MSYS2 UCRT64
// prefix as the Rust build. The destination must be a new directory.
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

const [prefix, executable, output] = process.argv.slice(2);
if (!output) {
    throw new Error("Usage: node scripts/bundle-windows.cjs <ucrt64> <lan-mouse.exe> <output>");
}
const bin = path.join(prefix, "bin");
const appBin = path.join(output, "bin");
fs.mkdirSync(output);
fs.mkdirSync(appBin);

function copy(relative) {
    fs.cpSync(path.join(prefix, relative), path.join(output, relative), { recursive: true });
}

// Follow imports of both the executable and dynamically loaded image codecs.
// Leave Windows system DLLs on the host.
const seen = new Set();
function copyImports(file) {
    const imports = execFileSync(path.join(bin, "objdump.exe"), ["-p", file], {
        encoding: "utf8", maxBuffer: 128 * 1024 * 1024,
    });
    for (const [, dll] of imports.matchAll(/DLL Name:\s*(\S+)/g)) {
        const name = dll.toLowerCase();
        if (seen.has(name)) continue;
        seen.add(name);
        const source = path.join(bin, dll);
        if (fs.existsSync(source)) {
            copy(path.join("bin", dll));
            copyImports(source);
        } else if (!name.startsWith("api-ms-") &&
                   !fs.existsSync(path.join(process.env.SystemRoot, "System32", dll))) {
            throw new Error("Missing dependency " + dll + " imported by " + file);
        }
    }
}

const exe = path.join(appBin, "lan-mouse.exe");
fs.copyFileSync(executable, exe);
copyImports(exe);

const codecs = "lib/gdk-pixbuf-2.0/2.10.0";
const loaders = path.join(codecs, "loaders");
for (const name of fs.readdirSync(path.join(prefix, loaders))) {
    if (!name.endsWith(".dll")) continue;
    const relative = path.join(loaders, name);
    copy(relative);
    copyImports(path.join(prefix, relative));
}
const cache = execFileSync(path.join(bin, "gdk-pixbuf-query-loaders.exe"), [], {encoding: "utf8"});
fs.writeFileSync(path.join(output, codecs, "loaders.cache"), cache.replace(/^# LoaderDir.*$/m, ""));
for (const relative of [
    "share/glib-2.0/schemas/gschemas.compiled",
    "share/icons/Adwaita",
    "share/icons/hicolor/index.theme",
    "etc/fonts",
    "share/licenses",
]) copy(relative);
for (const name of ["README.md", "LICENSE"]) fs.copyFileSync(name, path.join(output, name));

// Fail packaging if the client relies on the build machine's PATH.
const version = execFileSync(exe, ["--version"], {
    cwd: appBin, windowsHide: true, timeout: 20000, encoding: "utf8",
    env: { SystemRoot: process.env.SystemRoot, PATH: path.join(process.env.SystemRoot, "System32") },
});
if (!version.includes("lan-mouse ")) throw new Error("Client version check failed");
console.log(version);
