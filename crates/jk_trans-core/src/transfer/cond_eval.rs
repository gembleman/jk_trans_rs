#[inline(always)]
pub fn atom_on<X>(input: Option<X>, absent_test: bool, negated: bool, test: impl FnOnce(X) -> bool) -> bool {
    let holds = if absent_test { input.is_none() } else { input.is_some_and(test) };
    holds != negated
}

#[inline(always)]
pub fn any_term<A, T: AsRef<[A]>>(terms: &[T], mut hit: impl FnMut(&A) -> bool) -> bool {
    terms.iter().any(|term| term.as_ref().iter().all(&mut hit))
}

#[inline(always)]
pub fn dnf<A, T: AsRef<[A]>>(terms: &[T], hit: impl FnMut(&A) -> bool) -> bool {
    terms.is_empty() || any_term(terms, hit)
}
