function areaHash(area, offset, prime) {
	const canvas = document.querySelector("canvas");
	const pixels = canvas.getContext("2d").getImageData(area.x, area.y, area.width, area.height).data;
	const words = new Uint32Array(pixels.buffer);
	let hash = offset;
	for (let index = 0; index < words.length; index += 1) hash = Math.imul(hash ^ words[index], prime);
	return hash >>> 0;
}
