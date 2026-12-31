//! Decides whether statements about whole numbers contradict each other.
//!
//! This removes one unknown number at a time (Fourier-Motzkin elimination), rounds every bound
//! to a whole number, and tries each alternative of an "or". It can miss a contradiction, but
//! never finds one that isn't there.

use num_bigint::{BigInt, Sign};
use std::collections::BTreeMap;

/// The numbers that aren't known are told apart by an index.
type Coefficients = BTreeMap<usize, BigInt>;

/// A sum such as `2 * a - b + 3`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Linear {
    coefficients: Coefficients,
    constant: BigInt,
}

impl From<BigInt> for Linear {
    fn from(constant: BigInt) -> Self {
        Self {
            coefficients: Coefficients::new(),
            constant,
        }
    }
}

impl Linear {
    pub(crate) fn unknown(index: usize) -> Self {
        Self {
            coefficients: Coefficients::from([(index, BigInt::from(1_u32))]),
            constant: BigInt::default(),
        }
    }
    /// Its value, if that doesn't depend on anything.
    pub(crate) fn number(&self) -> Option<&BigInt> {
        self.coefficients.is_empty().then_some(&self.constant)
    }
    /// `self + other * factor`
    pub(crate) fn plus(mut self, other: &Self, factor: &BigInt) -> Self {
        for (index, coefficient) in &other.coefficients {
            let sum = self.coefficients.entry(*index).or_default();
            *sum += coefficient * factor;
            if sum.sign() == Sign::NoSign {
                self.coefficients.remove(index);
            }
        }
        self.constant += &other.constant * factor;
        self
    }
    pub(crate) fn times(&self, factor: &BigInt) -> Self {
        Self::default().plus(self, factor)
    }
    pub(crate) fn minus(self, other: &Self) -> Self {
        self.plus(other, &BigInt::from(-1_i32))
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Formula {
    /// The sum is zero or less.
    AtMostZero(Linear),
    All(Vec<Formula>),
    Any(Vec<Formula>),
}

impl Formula {
    pub(crate) fn constant(value: bool) -> Self {
        if value {
            Self::All(Vec::new())
        } else {
            Self::Any(Vec::new())
        }
    }
    pub(crate) fn at_most(left: Linear, right: &Linear) -> Self {
        Self::AtMostZero(left.minus(right))
    }
    pub(crate) fn less(left: Linear, right: &Linear) -> Self {
        let one = Linear::from(BigInt::from(1_u32));
        Self::at_most(left.plus(&one, &one.constant), right)
    }
    pub(crate) fn equal(left: &Linear, right: &Linear) -> Self {
        Self::All(vec![
            Self::at_most(left.clone(), right),
            Self::at_most(right.clone(), left),
        ])
    }
    pub(crate) fn differ(left: &Linear, right: &Linear) -> Self {
        Self::Any(vec![
            Self::less(left.clone(), right),
            Self::less(right.clone(), left),
        ])
    }
}

/// Whether a formula is false for every choice of the unknown numbers. This counts down the
/// work by the length of the sums it looks at, and gives up when that reaches zero.
pub(crate) fn is_impossible(formula: Formula, work: &mut usize) -> bool {
    Search { work }.refute(Bounds::default(), vec![formula], Vec::new())
}

struct Search<'a> {
    work: &'a mut usize,
}

impl Search<'_> {
    fn spend(&mut self, amount: usize) -> bool {
        *self.work = self.work.saturating_sub(amount);
        *self.work > 0
    }
    /// Whether the bounds, everything in `pending`, and one of each of the choices can't all
    /// be true.
    fn refute(
        &mut self,
        mut bounds: Bounds,
        mut pending: Vec<Formula>,
        mut choices: Vec<Vec<Formula>>,
    ) -> bool {
        while let Some(formula) = pending.pop() {
            match formula {
                Formula::AtMostZero(sum) => {
                    if !bounds.add(sum) {
                        return true;
                    }
                }
                Formula::All(formulas) => pending.extend(formulas.into_iter().rev()),
                Formula::Any(mut formulas) => match formulas.len() {
                    0 => return true,
                    1 => pending.append(&mut formulas),
                    _ => choices.push(formulas),
                },
            }
        }
        if self.eliminate(bounds.clone()) {
            return true;
        }
        if choices.is_empty() || *self.work == 0 {
            return false;
        }
        let choice = choices.remove(0);
        choice.into_iter().all(|formula| {
            crate::grow(|| self.refute(bounds.clone(), vec![formula], choices.clone()))
        })
    }
    /// Whether the bounds contradict each other.
    fn eliminate(&mut self, mut bounds: Bounds) -> bool {
        while self.spend(bounds.size() + 1)
            && let Some(index) = bounds.cheapest()
        {
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for (coefficients, constant) in std::mem::take(&mut bounds.0) {
                let Some(coefficient) = coefficients.get(&index).cloned() else {
                    bounds.0.insert(coefficients, constant);
                    continue;
                };
                let side = if coefficient.sign() == Sign::Plus {
                    &mut above
                } else {
                    &mut below
                };
                let sum = Linear {
                    coefficients,
                    constant,
                };
                side.push((coefficient, sum));
            }
            for (positive, upper) in &above {
                for (negative, lower) in &below {
                    if !self.spend(upper.coefficients.len() + lower.coefficients.len()) {
                        return false;
                    }
                    // The unknown number cancels out.
                    let sum = upper.times(&-negative).plus(lower, positive);
                    if !bounds.add(sum) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Sums that are zero or less. Of those that only differ in the constant, one says it all.
#[derive(Clone, Default)]
struct Bounds(BTreeMap<Coefficients, BigInt>);

impl Bounds {
    /// Returns false if the bound can't be true.
    fn add(&mut self, sum: Linear) -> bool {
        let Linear {
            mut coefficients,
            mut constant,
        } = sum;
        let divisor = coefficients.values().fold(BigInt::default(), divisor);
        if divisor.sign() == Sign::NoSign {
            return constant.sign() != Sign::Plus;
        }
        for coefficient in coefficients.values_mut() {
            *coefficient /= &divisor;
        }
        // The rest of the sum is a whole number, so the constant can be rounded up.
        let rounds_up = (&constant % &divisor).sign() == Sign::Plus;
        constant /= divisor;
        if rounds_up {
            constant += 1_u32;
        }
        let known = self
            .0
            .entry(coefficients)
            .or_insert_with(|| constant.clone());
        if *known < constant {
            *known = constant;
        }
        true
    }
    fn size(&self) -> usize {
        self.0.keys().map(BTreeMap::len).sum()
    }
    /// The unknown number to remove first. If it has no factor on one side, no whole number is
    /// lost by removing it. After that, the one that leaves the fewest bounds is best.
    fn cheapest(&self) -> Option<usize> {
        let mut sides: BTreeMap<usize, [Side; 2]> = BTreeMap::new();
        for (index, coefficient) in self.0.keys().flatten() {
            let side = usize::from(coefficient.sign() == Sign::Minus);
            let side = &mut sides.entry(*index).or_default()[side];
            side.count += 1;
            side.has_factor |= coefficient.magnitude().bits() > 1;
        }
        let cheapest = sides.into_iter().min_by_key(|(_, [above, below])| {
            let loses_numbers = above.has_factor && below.has_factor;
            (loses_numbers, above.count * below.count)
        });
        cheapest.map(|(index, _)| index)
    }
}

/// The bounds on one side of an unknown number.
#[derive(Default)]
struct Side {
    count: usize,
    has_factor: bool,
}

/// The greatest common divisor, which is never negative.
fn divisor(mut left: BigInt, right: &BigInt) -> BigInt {
    let mut right = right.clone();
    while right.sign() != Sign::NoSign {
        let rest = &left % &right;
        left = std::mem::replace(&mut right, rest);
    }
    if left.sign() == Sign::Minus {
        -left
    } else {
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNKNOWNS: usize = 3;
    /// The unknown numbers go from the negative of this to this.
    const LIMIT: i64 = 4;

    /// A small generator of numbers that always gives the same ones.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13_u32;
            self.0 ^= self.0 >> 7_u32;
            self.0 ^= self.0 << 17_u32;
            self.0 % limit
        }
        fn between(&mut self, limit: i64) -> BigInt {
            let count = u64::try_from(2 * limit + 1).unwrap();
            BigInt::from(self.below(count)) - limit
        }
        fn formula(&mut self, depth: usize) -> Formula {
            let kind = if depth == 0 { 0 } else { self.below(3) };
            if kind == 0 {
                let constant = Linear::from(self.between(8));
                return Formula::AtMostZero((0..UNKNOWNS).fold(constant, |sum, index| {
                    sum.plus(&Linear::unknown(index), &self.between(3))
                }));
            }
            let count = self.below(4);
            let parts = (0..count).map(|_| self.formula(depth - 1)).collect();
            if kind == 1 {
                Formula::All(parts)
            } else {
                Formula::Any(parts)
            }
        }
    }

    fn holds(formula: &Formula, numbers: &[BigInt]) -> bool {
        match formula {
            Formula::AtMostZero(sum) => {
                let terms = sum.coefficients.iter();
                let total: BigInt = terms.map(|(index, factor)| factor * &numbers[*index]).sum();
                (total + &sum.constant).sign() != Sign::Plus
            }
            Formula::All(parts) => parts.iter().all(|part| holds(part, numbers)),
            Formula::Any(parts) => parts.iter().any(|part| holds(part, numbers)),
        }
    }

    #[test]
    fn contradictions_are_real() {
        let mut random = Random(0x5eed);
        let limit = Linear::from(BigInt::from(LIMIT));
        let limits = (0..UNKNOWNS).flat_map(|index| {
            let unknown = Linear::unknown(index);
            [
                Formula::at_most(unknown.clone(), &limit),
                Formula::at_most(limit.times(&BigInt::from(-1_i32)), &unknown),
            ]
        });
        let limits: Vec<_> = limits.collect();
        let range = || (-LIMIT..=LIMIT).map(BigInt::from);
        let (mut found, mut missed) = (0, 0);
        for _ in 0..2_000_u32 {
            let formula = random.formula(3);
            let is_possible = range().any(|a| {
                range()
                    .any(|b| range().any(|c| holds(&formula, &[a.clone(), b.clone(), c.clone()])))
            });
            let mut all = limits.clone();
            all.push(formula.clone());
            let is_impossible = is_impossible(Formula::All(all), &mut 100_000);
            assert!(!(is_possible && is_impossible), "{formula:?}");
            found += usize::from(is_impossible);
            missed += usize::from(!is_possible && !is_impossible);
        }
        assert!(found > 200, "only {found} contradictions");
        assert!(missed * 20 < found, "missed {missed} of {found}");
    }

    #[test]
    fn work_is_limited() {
        let zero = Linear::default();
        let unknown = Linear::unknown(0);
        let formula = Formula::All(vec![
            Formula::equal(&unknown, &zero),
            Formula::differ(&unknown, &zero),
        ]);
        assert!(is_impossible(formula.clone(), &mut 100));
        let mut work = 3;
        assert!(!is_impossible(formula, &mut work));
        assert_eq!(work, 0);
    }
}
