export async function readLibraries(manifest, read) {
    const [stdlib, dependencies] = await Promise.all([
        read(manifest.stdlib),
        Promise.all(manifest.dependencies.map(read)),
    ]);
    return { stdlib, dependencies };
}
