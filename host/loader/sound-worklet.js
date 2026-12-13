const PROCESSOR_NAME = "bekernel-pcm";
const CHANNELS = 2;

class PcmProcessor extends AudioWorkletProcessor {
	#exports;

	constructor(options) {
		super();
		const { module, ring } = options.processorOptions;
		const words = new Int32Array(ring);
		const samples = new Int16Array(ring);
		const imports = {
			ring: {
				load: Atomics.load.bind(Atomics, words),
				store: Atomics.store.bind(Atomics, words),
				add: Atomics.add.bind(Atomics, words),
				sample: Atomics.load.bind(Atomics, samples),
				store_sample: Atomics.store.bind(Atomics, samples),
			},
		};
		this.#exports = new WebAssembly.Instance(module, imports).exports;
	}

	process(_inputs, outputs) {
		const [left, right] = outputs[0] ?? [];
		if (left === undefined) return true;
		const frames = left.length;
		const at = this.#exports.render(frames);
		const rendered = new Float32Array(this.#exports.memory.buffer, at, frames * CHANNELS);
		left.set(rendered.subarray(0, frames));
		(right ?? left).set(rendered.subarray(frames));
		return true;
	}
}

registerProcessor(PROCESSOR_NAME, PcmProcessor);
