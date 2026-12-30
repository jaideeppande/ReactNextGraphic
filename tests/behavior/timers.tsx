// @test expect:t=0 wait:1050 expect:t=2 expect:late=no wait:1000 expect:t=4 expect:late=yes tapText:stop wait:2000 expect:t=4
// @test tapText:unmount wait:3000 expect:ticks=0
import React, { useEffect, useState } from 'react';
import { Pressable, Text, View } from 'react-native';

let ticks = 0;

function Clock() {
  const [t, setT] = useState(0);
  const [late, setLate] = useState(false);
  const [running, setRunning] = useState(true);
  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => {
      ticks++;
      setT(v => v + 1);
    }, 500);
    return () => clearInterval(id);
  }, [running]);
  useEffect(() => {
    const id = setTimeout(() => setLate(true), 1500);
    return () => clearTimeout(id);
  }, []);
  return (
    <View>
      <Text>t={t}</Text>
      <Text>late={late ? 'yes' : 'no'}</Text>
      <Pressable onPress={() => setRunning(false)}><Text>stop</Text></Pressable>
    </View>
  );
}

export default function App() {
  const [shown, setShown] = useState(true);
  const [now, setNow] = useState(0);
  useEffect(() => {
    const id = setTimeout(() => setNow(ticks), 2500);
    return () => clearTimeout(id);
  }, [shown]);
  return (
    <View>
      {shown && <Clock />}
      <Text>ticks={now}</Text>
      <Pressable onPress={() => setShown(false)}><Text>unmount</Text></Pressable>
    </View>
  );
}
