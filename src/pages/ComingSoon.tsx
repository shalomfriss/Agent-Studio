// Honest placeholder for areas defined by the spec but scheduled for a later
// milestone. Per the spec we do not present unbuilt controls as functional.

export function ComingSoon({ title, milestone }: { title: string; milestone: string }) {
  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">{title}</h1>
      </div>
      <div className="comingsoon">
        <p className="comingsoon__lead">This area is specified but not yet built.</p>
        <p className="comingsoon__meta">Planned for {milestone}.</p>
      </div>
    </div>
  );
}
