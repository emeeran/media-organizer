// Dedication: in loving remembrance of Tariq Al Fayad (1997–2020).

export default function Dedication() {
  return (
    <section className="dedication-page" aria-label="Dedication">
      <div className="memorial-card">
        <div className="memorial-candles" aria-hidden="true">
          <span className="candle c1"><span className="flame" /><span className="wax" /></span>
          <span className="candle c2"><span className="flame" /><span className="wax" /></span>
          <span className="candle c3"><span className="flame" /><span className="wax" /></span>
        </div>

        <div className="memorial-frame">
          <img src="/tariq.jpg" alt="Portrait of Tariq Al Fayad" draggable={false} />
          <span className="flower fl-tl" aria-hidden="true">❀</span>
          <span className="flower fl-tr" aria-hidden="true">✿</span>
          <span className="flower fl-bl" aria-hidden="true">✿</span>
          <span className="flower fl-br" aria-hidden="true">❀</span>
        </div>

        <h1 className="memorial-script">In Loving Remembrance</h1>
        <h2 className="memorial-name">TARIQ AL FAYAD</h2>
        <p className="memorial-years">1997 – 2020</p>
        <div className="memorial-rule" aria-hidden="true" />
        <p className="memorial-quote">“Forever in our hearts.”</p>
      </div>
    </section>
  );
}
