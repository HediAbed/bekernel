const LOADER_MODULE = "loader";
const CORE_FILE = "../loader.wasm";
const CORE_OPTIONS = { importedStringConstants: "'" };
const ATTACH_EXPORT = "host_attach";
const MEMORY_MODULE = "env";
const CLOCK_MODULE = "clock";
const TABLE_IMPORT = "__indirect_function_table";

async function compileFile(file, options) {
	const response = await fetch(new URL(file, import.meta.url));
	if (!response.ok) throw new Error(`${file} answered ${response.status}`);
	return WebAssembly.compile(await response.arrayBuffer(), options);
}

export async function compileHost(file, workletFile) {
	const [core, host, worklet] = await Promise.all([
		compileFile(CORE_FILE, CORE_OPTIONS),
		compileFile(file),
		workletFile === undefined || workletFile === null ? undefined : compileFile(workletFile),
	]);
	return { core, host, worklet };
}

export function instantiateHost(modules, init) {
	const loader = new WebAssembly.Instance(modules.core, globalThis).exports;
	const imports = {
		[LOADER_MODULE]: loader,
		[MEMORY_MODULE]: { [TABLE_IMPORT]: loader.functions },
		[CLOCK_MODULE]: { monotonic: performance.now.bind(performance), wall: Date.now },
	};
	const { exports } = new WebAssembly.Instance(modules.host, imports);
	loader.js_attach(exports, loader, import.meta.url, { host: modules.host, init, worklet: modules.worklet });
	exports[ATTACH_EXPORT]();
	return { exports, loader };
}
