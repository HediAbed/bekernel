import { compileHost, instantiateHost } from "../host/loader/instantiate.js";

const TESTS_FILE = "../tests.wasm";
const START_EXPORT = "host_start";

compileHost(TESTS_FILE).then((modules) => instantiateHost(modules).exports[START_EXPORT]());
