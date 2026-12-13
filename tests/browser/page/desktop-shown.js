function desktopShown(unsizedWidth, half) {
	const canvas = document.querySelector("canvas");
	if (!canvas || canvas.width === unsizedWidth) return false;
	const box = canvas.getBoundingClientRect();
	return document.elementFromPoint(box.left + box.width / half, box.top + box.height / half) === canvas;
}
