// @test expect:log=child+1,parent+1 expect:n=1 tapText:bump expect:n=2 expect:log=child+1,parent+1,child-1,parent-1,child+2,parent+2
// @test tapText:hide expect:gone expect:log=child+1,parent+1,parent-1,child-1
// @test tapText:twice expect:n=3 tapText:same expect:n=3 expect:renders=4
// @test expect:memo=1 tapText:other tapText:other expect:memo=1 expect:ref=0
// @test tapText:twice expect:step=20 tapText:undo expect:step=0
import React, { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react';
import { Pressable, Text, View } from 'react-native';

const log: string[] = [];

function Child({ n }: { n: number }) {
  useEffect(() => {
    log.push(`child+${n}`);
    return () => {
      log.push(`child-${n}`);
    };
  }, [n]);
  return <Text>child</Text>;
}

function Parent({ n }: { n: number }) {
  useEffect(() => {
    log.push(`parent+${n}`);
    return () => {
      log.push(`parent-${n}`);
    };
  }, [n]);
  return <Child n={n} />;
}

function Button({ title, onPress }: { title: string; onPress: () => void }) {
  return (
    <Pressable onPress={onPress} style={{ padding: 8 }}>
      <Text>{title}</Text>
    </Pressable>
  );
}

type Action = { type: 'add'; by: number } | { type: 'reset' };
function reduce(s: number, a: Action): number {
  return a.type === 'add' ? s + a.by : 0;
}

let memoRuns = 0;
let renders = 0;

export default function App() {
  const [n, setN] = useState(1);
  const [shown, setShown] = useState(true);
  const [other, setOther] = useState(() => 0);
  const [step, dispatch] = useReducer(reduce, 0);
  const [, tick] = useState(0);
  const ref = useRef(0);
  const twice = useMemo(() => {
    memoRuns++;
    return n * 2;
  }, [n]);
  const same = useCallback(() => setN(v => v), []);
  renders++;

  // Shows what the effects logged, which happens after this component rendered.
  const [seen, setSeen] = useState('');
  useEffect(() => {
    setSeen(log.join());
  }, [n, shown]);

  return (
    <View style={{ paddingTop: 20 }}>
      {shown ? <Parent n={n} /> : <Text>gone</Text>}
      <Text>n={n}</Text>
      <Text>log={seen}</Text>
      <Text>memo={memoRuns}</Text>
      <Text>twice={twice}</Text>
      <Text>ref={ref.current}</Text>
      <Text>step={step}</Text>
      <Text>renders={renders}</Text>
      <Button title="bump" onPress={() => setN(n + 1)} />
      <Button title="hide" onPress={() => setShown(false)} />
      <Button title="other" onPress={() => { ref.current++; ref.current--; setOther(other + 1); }} />
      <Button title="same" onPress={same} />
      <Button title="undo" onPress={() => dispatch({ type: 'reset' })} />
      <Button
        title="twice"
        onPress={() => {
          setN(v => v + 1);
          setN(v => v + 1);
          dispatch({ type: 'add', by: 10 });
          dispatch({ type: 'add', by: 10 });
          tick(v => v);
        }}
      />
    </View>
  );
}
