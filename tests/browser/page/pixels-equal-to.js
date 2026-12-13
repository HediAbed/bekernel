function pixelsEqualTo(area, color, channels) {
	const canvas = document.querySelector("canvas");
	const pixels = canvas.getContext("2d").getImageData(area.x, area.y, area.width, area.height).data;
	let found = 0;
	for (let index = 0; index < pixels.length; index += channels) {
		let matches = true;
		for (let channel = 0; channel < color.length && matches; channel += 1) matches = pixels[index + channel] === color[channel];
		if (matches) found += 1;
	}
	return found;
}
