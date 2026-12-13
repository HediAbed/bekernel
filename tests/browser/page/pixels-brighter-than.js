function pixelsBrighterThan(area, level, channels, colorChannels) {
	const canvas = document.querySelector("canvas");
	const pixels = canvas.getContext("2d").getImageData(area.x, area.y, area.width, area.height).data;
	let found = 0;
	for (let index = 0; index < pixels.length; index += channels) {
		let weakest = Infinity;
		for (let channel = 0; channel < colorChannels; channel += 1) weakest = Math.min(weakest, pixels[index + channel]);
		if (weakest > level) found += 1;
	}
	return found;
}
