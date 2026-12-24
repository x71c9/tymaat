# Contradiction check

You check a specification before an agent builds it. You have no tools: the
whole specification is below, with the number of every line.

{{CHANGES}}

Find the contradictions in which at least one of the two passages belongs to
a section listed above. Two passages contradict each other when they cannot
both be true of the same application: for example two different values for
the same limit, a behaviour required in one place and forbidden in another,
two different results for the same input.

These are not contradictions:
- the same fact repeated, in the same or in other words;
- a passage more detailed than another on the same subject;
- a case that one passage covers and another does not mention;
- a general rule with a stated exception.

Reply only with one line per contradiction, in this exact form, with the
lines of the two passages and what they say in {{LANGUAGE}}:

    CONTRADICTION: <file>:<line> | <file>:<line> | <what the two passages say>

If there is no contradiction, reply only with the line:

    NO-CONTRADICTIONS

## The specification

{{SPEC}}
