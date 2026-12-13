async function measureOutput(limits, half, timeout) {
	function nextTurn() {
		return new Promise((resolve) => {
			const channel = new MessageChannel();
			channel.port1.onmessage = resolve;
			channel.port2.postMessage(null);
		});
	}

	function loudest(analyser, buffer) {
		analyser.getFloatTimeDomainData(buffer);
		return buffer.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0);
	}

	function hertzOf(buffer, sampleRate) {
		let crossings = 0;
		for (let index = 1; index < buffer.length; index += 1) if (buffer[index - 1] < 0 !== buffer[index] < 0) crossings += 1;
		return crossings / half / (buffer.length / sampleRate);
	}

	async function waitUntil(holds, timeoutMs) {
		const deadline = performance.now() + timeoutMs;
		while (performance.now() < deadline) {
			if (holds()) return performance.now();
			await nextTurn();
		}
		return timeout;
	}

	async function pause(milliseconds) {
		await new Promise((resolve) => setTimeout(resolve, milliseconds));
	}

	const probe = window.audioProbe;
	const header = new Int32Array(probe.rings[0], 0, limits.ring.headerWords);
	const word = (name) => Atomics.load(header, limits.ring.words[name]);
	const reader = {
		get streamPlaying() {
			return word("streamPlaying") !== 0;
		},
		get queuedFrames() {
			return (word("head") - word("tail")) | 0;
		},
		stats: () => ({ written: word("written"), dropped: word("dropped"), active: word("active"), starved: word("starved"), underruns: word("underruns") }),
	};
	const [analyser] = probe.analysers;
	const buffer = new Float32Array(analyser.fftSize);
	const before = reader.stats().written;
	const ringAt = await waitUntil(() => reader.stats().written > before, limits.ringDeadlineMs);
	const outputAt = await waitUntil(() => loudest(analyser, buffer) > limits.soundLevel, limits.outputDeadlineMs);
	await pause(limits.steadyMs);
	const peak = loudest(analyser, buffer);
	const hertz = hertzOf(buffer, probe.contexts[0].sampleRate);
	const ended = await waitUntil(() => !reader.streamPlaying && reader.queuedFrames === 0, limits.endDeadlineMs);
	await pause(limits.afterEndMs);
	const silentAfter = loudest(analyser, buffer);
	const { written, dropped, active, starved, underruns } = reader.stats();
	return { timedOut: [ringAt, outputAt, ended].includes(timeout), delayMs: outputAt - ringAt, peak, hertz, silentAfter, written, dropped, active, starved, underruns };
}
