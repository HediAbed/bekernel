function removeAudioApi() {
	delete window.AudioContext;
	delete window.webkitAudioContext;
	delete window.AudioWorkletNode;
}
