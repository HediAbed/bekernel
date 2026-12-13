const BYTE_VALUES: usize = 256;
const ALPHABET: usize = BYTE_VALUES + 1;

fn sort_by_first_byte(data: &[u8], order: &mut [usize], rank: &mut [usize]) {
    let length = data.len();
    let mut counts = [0_usize; ALPHABET];
    for byte in data {
        counts[usize::from(*byte) + 1] += 1;
    }
    counts[0] = 1;
    for index in 1..ALPHABET {
        counts[index] += counts[index - 1];
    }
    let mut positions = [0_usize; ALPHABET];
    positions[1..].copy_from_slice(&counts[..ALPHABET - 1]);
    order[0] = length;
    rank[length] = 0;
    for (index, byte) in data.iter().enumerate() {
        let slot = usize::from(*byte) + 1;
        order[positions[slot]] = index;
        positions[slot] += 1;
        rank[index] = slot;
    }
}

fn stable_sort_by_key(visit: Option<&[usize]>, keys: &[usize], out: &mut [usize], size: usize) {
    let mut counts = vec![0_usize; size + 1];
    for key in keys {
        counts[*key + 1] += 1;
    }
    for index in 1..=size {
        counts[index] += counts[index - 1];
    }
    for position in 0..keys.len() {
        let item = visit.map_or(position, |visited| visited[position]);
        let slot = &mut counts[keys[item]];
        out[*slot] = item;
        *slot += 1;
    }
}

fn reassign_ranks(order: &[usize], rank: &[usize], second_key: &[usize], next: &mut [usize]) -> usize {
    next[order[0]] = 0;
    let mut classes = 1;
    for position in 1..order.len() {
        let current = order[position];
        let previous = order[position - 1];
        if rank[current] != rank[previous] || second_key[current] != second_key[previous] {
            classes += 1;
        }
        next[current] = classes - 1;
    }
    classes
}

pub fn suffix_array(data: &[u8]) -> Vec<usize> {
    let length = data.len();
    let entries = length + 1;
    let mut order = vec![0_usize; entries];
    let mut by_first_key = vec![0_usize; entries];
    let mut second_key = vec![0_usize; entries];
    let mut rank = vec![0_usize; entries];
    let mut next = vec![0_usize; entries];
    sort_by_first_byte(data, &mut order, &mut rank);
    let size = ALPHABET.max(entries);
    let mut width = 1;
    loop {
        for (index, key) in second_key.iter_mut().enumerate() {
            *key = if index + width <= length { rank[index + width] } else { 0 };
        }
        stable_sort_by_key(None, &second_key, &mut by_first_key, size);
        stable_sort_by_key(Some(&by_first_key), &rank, &mut order, size);
        let classes = reassign_ranks(&order, &rank, &second_key, &mut next);
        std::mem::swap(&mut rank, &mut next);
        if classes == entries {
            return order;
        }
        width <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(data: &[u8]) -> Vec<usize> {
        let mut starts: Vec<usize> = (0..=data.len()).collect();
        starts.sort_by(|left, right| data[*left..].cmp(&data[*right..]));
        starts
    }

    #[test]
    fn orders_the_suffixes_of_a_text_including_the_empty_one_first() {
        for text in [b"banana".as_slice(), b"", b"aaaa", b"abracadabra", &[0, 255, 0, 255, 1]] {
            assert_eq!(suffix_array(text), naive(text), "{text:?}");
        }
    }

    #[test]
    fn orders_a_longer_repetitive_text() {
        let text: Vec<u8> = (0..2000_u32).map(|index| u8::try_from(index * index % 7).unwrap()).collect();
        assert_eq!(suffix_array(&text), naive(&text));
    }
}
