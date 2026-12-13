function audioState() {
	const [context] = window.audioProbe.contexts;
	return { contexts: window.audioProbe.contexts.length, state: context?.state ?? null, sampleRate: context?.sampleRate ?? 0 };
}
