function probeAudio(analyserSize) {
	const probe = { contexts: [], rings: [], analysers: [] };
	window.audioProbe = probe;
	const NativeContext = window.AudioContext;
	window.AudioContext = class extends NativeContext {
		constructor(options) {
			super(options);
			probe.contexts.push(this);
		}
	};
	const NativeNode = window.AudioWorkletNode;
	window.AudioWorkletNode = class extends NativeNode {
		constructor(context, name, options) {
			super(context, name, options);
			const analyser = context.createAnalyser();
			analyser.fftSize = analyserSize;
			this.connect(analyser);
			probe.analysers.push(analyser);
			probe.rings.push(options.processorOptions.ring);
		}
	};
}
