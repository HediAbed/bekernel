import { compileHost, instantiateHost } from "./instantiate.js";

const PARAMETERS = new URL(import.meta.url).searchParams;
const HOST_PARAMETER = "host";
const MESSAGE_PARAMETER = "init";
const WORKLET_PARAMETER = "worklet";
const MODULE_DIRECTORY = "../";
const START_EXPORT = "host_start";

const workletFile = () => (PARAMETERS.has(WORKLET_PARAMETER) ? `${MODULE_DIRECTORY}${PARAMETERS.get(WORKLET_PARAMETER)}` : null);

const rethrow = (error) =>
	setTimeout(() => {
		throw error;
	});

const start = (init) =>
	compileHost(`${MODULE_DIRECTORY}${PARAMETERS.get(HOST_PARAMETER)}`, workletFile())
		.then((modules) => instantiateHost(modules, init).exports[START_EXPORT]())
		.catch(rethrow);

if (PARAMETERS.has(MESSAGE_PARAMETER)) globalThis.addEventListener("message", (event) => start(event.data), { once: true });
else start();
